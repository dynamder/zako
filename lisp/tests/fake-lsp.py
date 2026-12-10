"""A minimal LSP server used by the zako integration checks.

Not a real analyzer: it answers initialize/definition/hover and publishes one
fixed diagnostic whenever a document is opened or changed, which is enough to
exercise the client end to end.
"""

import json
import sys

URI = None
APPLY_SENT = False


def send_apply_edit(uri):
    write_message(
        {
            "jsonrpc": "2.0",
            "id": "edit-1",
            "method": "workspace/applyEdit",
            "params": {
                "edit": {
                    "changes": {
                        uri: [
                            {
                                "range": {
                                    "start": {"line": 0, "character": 0},
                                    "end": {"line": 0, "character": 12},
                                },
                                "newText": "(define y 2)",
                            }
                        ]
                    }
                }
            },
        }
    )



def read_message():
    headers = {}
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        line = line.decode("ascii", "replace").strip()
        if not line:
            break
        key, _, value = line.partition(":")
        headers[key.strip().lower()] = value.strip()
    length = int(headers.get("content-length", "0"))
    return json.loads(sys.stdin.buffer.read(length))


def write_message(message):
    body = json.dumps(message).encode("utf-8")
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body))
    sys.stdout.buffer.write(body)
    sys.stdout.buffer.flush()


def publish(uri):
    write_message(
        {
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {
                "uri": uri,
                "diagnostics": [
                    {
                        "range": {
                            "start": {"line": 0, "character": 0},
                            "end": {"line": 0, "character": 3},
                        },
                        "severity": 1,
                        "message": "fake error",
                    },
                    {
                        "range": {
                            "start": {"line": 1, "character": 1},
                            "end": {"line": 1, "character": 2},
                        },
                        "severity": 2,
                        "message": "fake warning",
                    },
                    {
                        "range": {
                            "start": {"line": 1, "character": 9},
                            "end": {"line": 1, "character": 10},
                        },
                        "severity": 3,
                        "message": "fake info",
                    },
                ],
            },
        }
    )


def main():
    global URI, APPLY_SENT
    while True:
        message = read_message()
        if message is None:
            return
        if "method" not in message:
            continue
        method = message.get("method")
        if method == "initialize":
            write_message(
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": {
                        "capabilities": {
                            "positionEncoding": "utf-16",
                            "textDocumentSync": {"change": 2, "save": {"includeText": True}},
                            "hoverProvider": True,
                            "definitionProvider": True,
                            "documentSymbolProvider": True,
                            "foldingRangeProvider": True,
                        }
                    },
                }
            )
        elif method == "initialized":
            continue
        elif method == "textDocument/didOpen":
            URI = message["params"]["textDocument"]["uri"]
            publish(URI)
            if not APPLY_SENT:
                APPLY_SENT = True
                send_apply_edit(URI)
        elif method == "textDocument/didChange":
            URI = message["params"]["textDocument"]["uri"]
            publish(URI)
        elif method == "textDocument/foldingRange":
            write_message(
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": [{"startLine": 0, "endLine": 1, "kind": "region"}],
                }
            )
        elif method == "textDocument/documentSymbol":
            write_message(
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": [
                        {
                            "name": "fake",
                            "kind": 12,
                            "range": {
                                "start": {"line": 0, "character": 0},
                                "end": {"line": 1, "character": 11},
                            },
                            "selectionRange": {
                                "start": {"line": 0, "character": 0},
                                "end": {"line": 0, "character": 7},
                            },
                            "children": [
                                {
                                    "name": "inner",
                                    "kind": 12,
                                    "range": {
                                        "start": {"line": 0, "character": 1},
                                        "end": {"line": 0, "character": 7},
                                    },
                                    "selectionRange": {
                                        "start": {"line": 0, "character": 1},
                                        "end": {"line": 0, "character": 6},
                                    },
                                }
                            ],
                        }
                    ],
                }
            )
        elif method == "textDocument/definition":
            write_message(
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": {
                        "uri": URI,
                        "range": {
                            "start": {"line": 1, "character": 2},
                            "end": {"line": 1, "character": 7},
                        },
                    },
                }
            )
        elif method == "textDocument/hover":
            write_message(
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": {"contents": {"kind": "plaintext", "value": "fake hover"}},
                }
            )
        elif method == "shutdown":
            write_message({"jsonrpc": "2.0", "id": message["id"], "result": None})
        elif method == "exit":
            return
        elif "id" in message:
            write_message({"jsonrpc": "2.0", "id": message["id"], "result": None})


if __name__ == "__main__":
    main()
