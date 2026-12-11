use crate::harness::spawn_daemon;

#[test]
fn daemon_serves_private_context_to_remote_clients() {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use crate::support::root;
    use zako_protocol::{
        Client, ClientMessage, ClientRole, QueryResult, RemoteClient, ServerMessage,
    };

    fn connect(endpoint: &str) -> Arc<RemoteClient> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match RemoteClient::connect(
                endpoint,
                ClientRole::Cli,
                root(),
                "test".to_string(),
                Arc::new(|| {}),
            ) {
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

    fn eval(client: &Arc<RemoteClient>, id: u64, source: &str) -> String {
        client.send(ClientMessage::Eval {
            id,
            source: source.to_string(),
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if Instant::now() >= deadline {
                panic!("timed out waiting for eval {id}");
            }
            match client.recv_timeout(Duration::from_millis(50)) {
                Some(ServerMessage::Reply {
                    id: reply_id,
                    result: QueryResult::Text(text),
                }) if reply_id == id => return text,
                Some(ServerMessage::Reply {
                    id: reply_id,
                    result: QueryResult::Error(error),
                }) if reply_id == id => panic!("eval error: {error}"),
                Some(_) | None => {}
            }
        }
    }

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
    let visible = eval(&second, 3, "(map buffer-name (buffer-list))");
    assert!(visible.contains(" *client-2*"), "second context: {visible}");
    assert!(!visible.contains(" *client-1*"), "private leak: {visible}");

    first.send(ClientMessage::Detach);
    assert_eq!(eval(&second, 4, "(buffer-text (current-buffer))"), "");
}

#[test]
fn private_buffers_are_not_reachable_from_other_clients() {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use crate::support::root;
    use zako_protocol::{
        Client, ClientMessage, ClientRole, QueryResult, RemoteClient, ServerMessage,
    };

    fn connect(endpoint: &str) -> Arc<RemoteClient> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match RemoteClient::connect(
                endpoint,
                ClientRole::Cli,
                root(),
                "isolation-test".to_string(),
                Arc::new(|| {}),
            ) {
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
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use crate::support::root;
    use zako_protocol::{
        Client, ClientMessage, ClientRole, QueryResult, RemoteClient, ServerMessage,
    };

    fn connect(endpoint: &str) -> Arc<RemoteClient> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match RemoteClient::connect(
                endpoint,
                ClientRole::Cli,
                root(),
                "interrupt-test".to_string(),
                Arc::new(|| {}),
            ) {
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
