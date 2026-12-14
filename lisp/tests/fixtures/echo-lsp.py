"""Test LSP server that echoes synced document text in hover/symbol replies."""

import json
import sys

docs = {}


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


def main():
    while True:
        message = read_message()
        if message is None:
            return
        if "method" not in message:
            continue
        method = message.get("method")
        params = message.get("params") or {}
        if method == "initialize":
            write_message(
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": {
                        "capabilities": {
                            "positionEncoding": "utf-16",
                            "textDocumentSync": {"change": 1, "save": {"includeText": True}},
                            "hoverProvider": True,
                            "documentSymbolProvider": True,
                            "foldingRangeProvider": True,
                        }
                    },
                }
            )
        elif method == "textDocument/didOpen":
            doc = params.get("textDocument", {})
            docs[doc.get("uri")] = doc.get("text", "")
        elif method == "textDocument/didChange":
            uri = params.get("textDocument", {}).get("uri")
            changes = params.get("contentChanges", [])
            if changes:
                docs[uri] = changes[-1].get("text", docs.get(uri, ""))
        elif method == "textDocument/hover":
            uri = params.get("textDocument", {}).get("uri")
            write_message(
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": {
                        "contents": {
                            "kind": "plaintext",
                            "value": "ECHO:" + docs.get(uri, "<missing>"),
                        }
                    },
                }
            )
        elif method == "textDocument/documentSymbol":
            uri = params.get("textDocument", {}).get("uri")
            text = docs.get(uri, "<missing>")
            write_message(
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": [
                        {
                            "name": "SYM:" + text,
                            "kind": 12,
                            "range": {
                                "start": {"line": 0, "character": 0},
                                "end": {"line": 0, "character": 1},
                            },
                            "selectionRange": {
                                "start": {"line": 0, "character": 0},
                                "end": {"line": 0, "character": 1},
                            },
                        }
                    ],
                }
            )
        elif method == "textDocument/foldingRange":
            write_message({"jsonrpc": "2.0", "id": message["id"], "result": []})
        elif method == "shutdown":
            write_message({"jsonrpc": "2.0", "id": message["id"], "result": None})
        elif method == "exit":
            return
        elif "id" in message:
            write_message({"jsonrpc": "2.0", "id": message["id"], "result": None})


if __name__ == "__main__":
    main()
