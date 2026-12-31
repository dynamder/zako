"""A minimal LSP server used by the zako behavior checks.

Not a real analyzer: it answers initialize/definition/hover/completion/
references/rename/formatting and publishes three fixed diagnostics whenever a
document is opened or changed, which is enough to exercise the client end to
end.
"""

import json
import sys
import time

URI = None
APPLY_SENT = False
ARGS = sys.argv[1:]
NO_SYMBOLS = "--no-symbols" in ARGS
NULL_SYMBOLS = "--null-symbols" in ARGS
SYMBOLS_ERROR = "--symbols-error" in ARGS
SLOW_SYMBOLS = "--slow-symbols" in ARGS
OUT_OF_RANGE_SYMBOLS = "--out-of-range-symbols" in ARGS
SINGLE_COMPLETION = "--single-completion" in ARGS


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
                            **({} if NO_SYMBOLS else {"documentSymbolProvider": True}),
                            "foldingRangeProvider": True,
                            "referencesProvider": True,
                            "completionProvider": {"triggerCharacters": ["("]},
                            "renameProvider": {"prepareProvider": True},
                            "documentFormattingProvider": True,
                            "documentRangeFormattingProvider": True,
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
            if SYMBOLS_ERROR:
                write_message(
                    {
                        "jsonrpc": "2.0",
                        "id": message["id"],
                        "error": {"code": -32601, "message": "no symbols here"},
                    }
                )
            elif NULL_SYMBOLS:
                write_message({"jsonrpc": "2.0", "id": message["id"], "result": None})
            elif OUT_OF_RANGE_SYMBOLS:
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
                                    "start": {"line": 1, "character": 99},
                                    "end": {"line": 1, "character": 99},
                                },
                            }
                        ],
                    }
                )
            else:
                if SLOW_SYMBOLS:
                    time.sleep(2.0)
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
                                        "children": [
                                            {
                                                "name": "leaf",
                                                "kind": 12,
                                                "range": {
                                                    "start": {"line": 0, "character": 4},
                                                    "end": {"line": 0, "character": 7},
                                                },
                                                "selectionRange": {
                                                    "start": {"line": 0, "character": 4},
                                                    "end": {"line": 0, "character": 7},
                                                },
                                            }
                                        ],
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
        elif method == "textDocument/completion":
            items = [
                {
                    "label": "display",
                    "kind": 3,
                    "detail": "procedure",
                    "documentation": {
                        "kind": "plaintext",
                        "value": "Show a value",
                    },
                    "textEdit": {
                        "range": {
                            "start": {"line": 1, "character": 9},
                            "end": {"line": 1, "character": 10},
                        },
                        "newText": "display",
                    },
                },
                {
                    "label": "do",
                    "kind": 14,
                    "insertText": "do",
                },
            ]
            if SINGLE_COMPLETION:
                items = items[:1]
            write_message(
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": {"isIncomplete": False, "items": items},
                }
            )
        elif method == "textDocument/references":
            write_message(
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": [
                        {
                            "uri": URI,
                            "range": {
                                "start": {"line": 0, "character": 8},
                                "end": {"line": 0, "character": 9},
                            },
                        },
                        {
                            "uri": URI,
                            "range": {
                                "start": {"line": 1, "character": 9},
                                "end": {"line": 1, "character": 10},
                            },
                        },
                    ],
                }
            )
        elif method == "textDocument/prepareRename":
            write_message(
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": {
                        "range": {
                            "start": {"line": 1, "character": 9},
                            "end": {"line": 1, "character": 10},
                        },
                        "placeholder": "x",
                    },
                }
            )
        elif method == "textDocument/rename":
            new_name = message["params"].get("newName", "renamed")
            write_message(
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": {
                        "changes": {
                            URI: [
                                {
                                    "range": {
                                        "start": {"line": 0, "character": 8},
                                        "end": {"line": 0, "character": 9},
                                    },
                                    "newText": new_name,
                                },
                                {
                                    "range": {
                                        "start": {"line": 1, "character": 9},
                                        "end": {"line": 1, "character": 10},
                                    },
                                    "newText": new_name,
                                },
                            ]
                        }
                    },
                }
            )
        elif method == "textDocument/formatting":
            write_message(
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": [
                        {
                            "range": {
                                "start": {"line": 0, "character": 0},
                                "end": {"line": 0, "character": 12},
                            },
                            "newText": "(define x 1)",
                        }
                    ],
                }
            )
        elif method == "textDocument/rangeFormatting":
            write_message(
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": [
                        {
                            "range": message["params"]["range"],
                            "newText": "formatted",
                        }
                    ],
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
