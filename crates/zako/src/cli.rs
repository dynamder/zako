//! In-process CLI client: a peer of the TUI that observes and drives the same
//! session through `ClientMessage`. It owns no editor state.

use std::io::{self, BufRead, Write};
use std::sync::Arc;
use std::time::Duration;

use zako_core::{InputEvent, KeyInput};
use zako_protocol::{Client, ClientMessage, Query, QueryResult, ServerMessage};

const COMMANDS: &str =
    "commands: :frame, :version, :keys KEYS, :eval SRC, :quit; a bare line is eval";

pub fn run(client: Arc<dyn Client>) -> Result<(), String> {
    let stdin = io::stdin();
    let mut next_id = 0u64;
    println!("zako cli (attached to session 0)");
    println!("{COMMANDS}");

    loop {
        print!("zako> ");
        io::stdout().flush().map_err(|error| error.to_string())?;
        let mut line = String::new();
        if stdin
            .lock()
            .read_line(&mut line)
            .map_err(|error| error.to_string())?
            == 0
        {
            break;
        }
        let input = line.trim();
        if input.is_empty() {
            continue;
        }

        next_id += 1;
        let id = next_id;
        if input == ":quit" {
            break;
        } else if input == ":frame" {
            let result = exchange(
                &client,
                id,
                ClientMessage::Query {
                    id,
                    query: Query::Frame,
                },
            )?;
            print_result(result);
        } else if input == ":version" {
            let result = exchange(
                &client,
                id,
                ClientMessage::Query {
                    id,
                    query: Query::Version,
                },
            )?;
            print_result(result);
        } else if let Some(rest) = input.strip_prefix(":keys ") {
            send_keys(&client, rest);
        } else if let Some(rest) = input.strip_prefix(":eval ") {
            let result = exchange(
                &client,
                id,
                ClientMessage::Eval {
                    id,
                    source: rest.to_string(),
                },
            )?;
            print_result(result);
        } else if input == ":eval" {
            eprintln!("eval needs a source expression");
        } else if let Some(rest) = input.strip_prefix(':') {
            eprintln!("unknown command: :{rest}\n{COMMANDS}");
        } else {
            let result = exchange(
                &client,
                id,
                ClientMessage::Eval {
                    id,
                    source: input.to_string(),
                },
            )?;
            print_result(result);
        }
    }

    Ok(())
}

fn send_keys(client: &Arc<dyn Client>, spec: &str) {
    let chords = zako_core::key::parse_kbd(spec);
    if chords.is_empty() {
        eprintln!("no keys parsed from {spec:?}");
        return;
    }
    for chord in chords {
        client.send(ClientMessage::Input(InputEvent::Key(KeyInput::press(
            chord,
        ))));
    }
    println!("sent");
}

fn exchange(
    client: &Arc<dyn Client>,
    id: u64,
    message: ClientMessage,
) -> Result<QueryResult, String> {
    client.send(message);
    loop {
        if client.is_stopped() {
            return Err("session stopped".to_string());
        }
        if let Some(ServerMessage::Reply {
            id: reply_id,
            result,
        }) = client.recv_timeout(Duration::from_millis(100))
            && reply_id == id
        {
            return Ok(result);
        }
    }
}

fn print_result(result: QueryResult) {
    match result {
        QueryResult::Text(text) => println!("{text}"),
        QueryResult::Frame(frame) => print!("{}", zako_tui::render_text(&frame)),
        QueryResult::Error(error) => eprintln!("error: {error}"),
    }
}
