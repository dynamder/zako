use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::harness::{run_to_exit, spawn_daemon, unused_endpoint, zako};
use crate::support::root;
use zako_protocol::{Client, ClientMessage, ClientRole, QueryResult, RemoteClient, ServerMessage};

fn connect(endpoint: &str) -> Arc<RemoteClient> {
    connect_role(endpoint, ClientRole::Cli)
}

fn connect_role(endpoint: &str, role: ClientRole) -> Arc<RemoteClient> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match RemoteClient::connect(endpoint, role, root(), "test".to_string(), Arc::new(|| {})) {
            Ok(client) => return client,
            Err(error) => {
                if Instant::now() >= deadline {
                    panic!("connect {endpoint}: {error}");
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn try_eval(client: &Arc<RemoteClient>, id: u64, source: &str) -> Result<String, String> {
    client.send(ClientMessage::Eval {
        id,
        source: source.to_string(),
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if Instant::now() >= deadline {
            return Err(format!("timed out waiting for eval {id}"));
        }
        match client.recv_timeout(Duration::from_millis(50)) {
            Some(ServerMessage::Reply {
                id: reply_id,
                result: QueryResult::Text(text),
            }) if reply_id == id => return Ok(text),
            Some(ServerMessage::Reply {
                id: reply_id,
                result: QueryResult::Error(error),
            }) if reply_id == id => return Err(error),
            Some(_) | None => {}
        }
    }
}

fn eval(client: &Arc<RemoteClient>, id: u64, source: &str) -> String {
    try_eval(client, id, source).unwrap_or_else(|error| panic!("eval error: {error}"))
}

#[test]
fn daemon_serves_private_context_to_remote_clients() {
    let daemon = spawn_daemon();
    let endpoint = daemon.endpoint.clone();

    let first = connect(&endpoint);
    assert_eq!(
        eval(&first, 1, "(buffer-name (current-buffer))"),
        " *client-1*"
    );
    assert!(eval(&first, 2, "(insert \"AI\")").contains('2'));
    assert_eq!(eval(&first, 5, "(buffer-text (current-buffer))"), "AI");

    let second = connect(&endpoint);
    assert_eq!(
        eval(&second, 3, "(buffer-name (current-buffer))"),
        " *client-2*"
    );
    let visible = eval(&second, 6, "(map buffer-name (buffer-list))");
    assert!(
        !visible.contains("client-"),
        "private contexts must not be listed: {visible}"
    );
    assert!(!visible.contains(" *client-1*"), "private leak: {visible}");

    first.send(ClientMessage::Detach);
    assert_eq!(eval(&second, 4, "(buffer-text (current-buffer))"), "");
}

#[test]
fn private_buffers_are_not_reachable_from_other_clients() {
    fn buffer_id(text: &str) -> u64 {
        text.trim().parse().expect("buffer id is a number")
    }

    let daemon = spawn_daemon();
    let endpoint = daemon.endpoint.clone();

    let owner = connect(&endpoint);
    eval(&owner, 1, "(insert \"TOPSECRET-A\")");
    assert_eq!(
        eval(&owner, 2, "(buffer-text (current-buffer))"),
        "TOPSECRET-A"
    );
    let secret = buffer_id(&eval(&owner, 3, "(%current-buffer)"));

    let intruder = connect(&endpoint);
    assert_eq!(
        eval(&intruder, 10, "(buffer-name (current-buffer))"),
        " *client-2*"
    );
    let own = buffer_id(&eval(&intruder, 11, "(%current-buffer)"));
    assert!(
        secret.abs_diff(own) <= 4,
        "owner buffer {secret} is outside the guessed range around {own}"
    );

    let listed = eval(
        &intruder,
        12,
        "(map (lambda (buffer) (string-append (buffer-name buffer) \"|\" (buffer-text buffer))) \
         (buffer-list))",
    );
    assert!(
        !listed.contains("client-1"),
        "private buffer is listed to another client: {listed}"
    );
    assert!(
        !listed.contains("TOPSECRET-A"),
        "private text is listed to another client: {listed}"
    );

    let mut readable = Vec::new();
    for id in own.saturating_sub(4)..=own.saturating_add(4) {
        let text = try_eval(&intruder, 100 + id, &format!("(%buffer-text {id})"));
        if let Ok(text) = text
            && text.contains("TOPSECRET-A")
        {
            readable.push((id, text));
        }
    }
    let kill = try_eval(&intruder, 200, &format!("(%buffer-kill {secret})"));

    assert!(
        readable.is_empty() && kill.is_err(),
        "client B (buffer {own}) reached client A's private buffer {secret}: \
         readable={readable:?}, kill={kill:?}"
    );
}

#[test]
fn daemon_interrupt_stops_a_running_eval() {
    let daemon = spawn_daemon();
    let endpoint = daemon.endpoint.clone();
    let client = connect(&endpoint);

    client.send(ClientMessage::Eval {
        id: 1,
        source: "(let loop () (loop))".to_string(),
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut interrupted = false;
    while Instant::now() < deadline {
        client.interrupt();
        match client.recv_timeout(Duration::from_millis(100)) {
            Some(ServerMessage::Reply {
                id: 1,
                result: QueryResult::Error(message),
            }) => {
                assert!(
                    message.to_lowercase().contains("interrupt"),
                    "unexpected error: {message}"
                );
                interrupted = true;
                break;
            }
            Some(ServerMessage::Reply { id: 1, .. }) => {
                panic!("eval finished without being interrupted")
            }
            Some(_) | None => {}
        }
    }
    assert!(interrupted, "running eval was not interrupted");

    client.send(ClientMessage::Eval {
        id: 2,
        source: "(+ 1 2)".to_string(),
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < deadline, "owner did not resume");
        match client.recv_timeout(Duration::from_millis(100)) {
            Some(ServerMessage::Reply {
                id: 2,
                result: QueryResult::Text(text),
            }) => {
                assert_eq!(text, "3");
                break;
            }
            Some(ServerMessage::Reply {
                id: 2,
                result: QueryResult::Error(error),
            }) => panic!("eval after interrupt failed: {error}"),
            Some(_) | None => {}
        }
    }
}

#[test]
fn connect_without_a_daemon_fails_fast() {
    let endpoint = unused_endpoint();
    let start = Instant::now();
    let output = zako()
        .env("ZAKO_ENDPOINT", &endpoint)
        .args(["--connect", "--eval", "(+ 1 2)"])
        .output()
        .expect("run --connect");
    assert!(!output.status.success(), "connect unexpectedly succeeded");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no running daemon"), "stderr: {stderr}");
    assert!(stderr.contains("zako --daemon"), "stderr: {stderr}");
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "connect waited {:?} for a missing daemon",
        start.elapsed()
    );
}

#[test]
fn second_daemon_refuses_the_endpoint() {
    let daemon = spawn_daemon();
    let output = run_to_exit(
        zako()
            .env("ZAKO_ENDPOINT", &daemon.endpoint)
            .arg("--daemon"),
        Duration::from_secs(10),
    );
    assert!(!output.status.success(), "second daemon bound the endpoint");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("daemon already running"),
        "stderr: {stderr}"
    );
    assert!(stderr.contains("pid "), "stderr: {stderr}");
}

#[test]
fn attach_to_a_silent_endpoint_times_out() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind silent server");
    let endpoint = format!("tcp://{}", listener.local_addr().expect("local address"));
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut buffer = [0u8; 4096];
        // Hold the connection without answering until the client gives up.
        while !matches!(stream.read(&mut buffer), Ok(0) | Err(_)) {}
    });

    let start = Instant::now();
    let output = zako()
        .env("ZAKO_ENDPOINT", &endpoint)
        .args(["--connect", "--eval", "(+ 1 2)"])
        .output()
        .expect("run --connect");
    assert!(!output.status.success(), "connect unexpectedly succeeded");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("daemon busy"), "stderr: {stderr}");
    assert!(
        start.elapsed() >= Duration::from_secs(2),
        "connect gave up before the owner could answer: {:?}",
        start.elapsed()
    );
    server.join().expect("silent server");
}

#[test]
fn daemon_stops_when_the_session_quits() {
    let mut daemon = spawn_daemon();
    let client = connect_role(&daemon.endpoint, ClientRole::Tui);
    client.send(ClientMessage::Quit);
    assert!(
        daemon.wait_exit(Duration::from_secs(10)),
        "daemon kept running after the session quit"
    );
}
