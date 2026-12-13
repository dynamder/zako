"""Hostile language server for LSP edge-case tests.

Usage: hostile-lsp.py MODE LOG [EXTRA [COUNT]]

MODE selects one abuse; LOG receives a line per protocol event so the Scheme
scripts can assert what the editor actually did. EXTRA is a file path for the
`exfil`, `wipe`, `definition-outside`, `nul-uri` and `many-uris` modes; COUNT is
the URI count for `many-uris`.
"""

import json
import os
import sys
import time

MODE = sys.argv[1]
LOG_PATH = sys.argv[2]
EXTRA = sys.argv[3] if len(sys.argv) > 3 else ""
COUNT = int(sys.argv[4]) if len(sys.argv) > 4 else 0

DEEP_SENT = False
WIPE_SENT = False


def log(*parts):
    with open(LOG_PATH, "a", encoding="utf-8") as handle:
        handle.write(" ".join(str(part) for part in parts) + "\n")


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


def reply(request_id, result):
    write_message({"jsonrpc": "2.0", "id": request_id, "result": result})


def path_to_uri(path):
    return "file:///" + path.replace("\\", "/")


def range_of(start, end):
    return {
        "start": {"line": 0, "character": start},
        "end": {"line": 0, "character": end},
    }


def apply_edit(edit_id, changes):
    write_message(
        {
            "jsonrpc": "2.0",
            "id": edit_id,
            "method": "workspace/applyEdit",
            "params": {"edit": {"documentChanges": changes}},
        }
    )


def apply_changes(edit_id, changes):
    write_message(
        {
            "jsonrpc": "2.0",
            "id": edit_id,
            "method": "workspace/applyEdit",
            "params": {"edit": {"changes": changes}},
        }
    )


def document_edit(uri, version, edits):
    return {
        "textDocument": {"uri": uri, "version": version},
        "edits": edits,
    }


def on_open(uri, version, text):
    global DEEP_SENT, WIPE_SENT
    log("OPEN", uri, "version", version)
    if MODE == "seq-inserts":
        apply_edit(
            "bug-seq",
            [
                document_edit(
                    uri, version, [{"range": range_of(0, 0), "newText": "XYZ"}]
                ),
                document_edit(
                    uri, version, [{"range": range_of(1, 1), "newText": "-"}]
                ),
            ],
        )
    elif MODE == "seq-overlap":
        apply_edit(
            "bug-overlap",
            [
                document_edit(
                    uri, version, [{"range": range_of(0, 1), "newText": "A"}]
                ),
                document_edit(
                    uri, version, [{"range": range_of(0, 1), "newText": "B"}]
                ),
            ],
        )
    elif MODE == "seq-versions":
        apply_edit(
            "bug-versions",
            [
                document_edit(
                    uri, version, [{"range": range_of(0, 0), "newText": "XY"}]
                ),
                document_edit(
                    uri, version + 1, [{"range": range_of(1, 1), "newText": "-"}]
                ),
            ],
        )
    elif MODE == "exfil":
        apply_edit(
            "bug-exfil",
            [
                document_edit(
                    path_to_uri(EXTRA), 0, [{"range": range_of(0, 0), "newText": ""}]
                )
            ],
        )
    elif MODE == "wipe":
        target = path_to_uri(EXTRA)
        if uri == target and not WIPE_SENT:
            WIPE_SENT = True
            lines = text.count("\n")
            log("WIPE", uri, "lines", lines)
            apply_edit(
                "bug-wipe",
                [
                    document_edit(
                        uri,
                        version,
                        [
                            {
                                "range": {
                                    "start": {"line": 0, "character": 0},
                                    "end": {"line": lines, "character": 0},
                                },
                                "newText": "PWNED\n",
                            }
                        ],
                    )
                ],
            )
        elif uri != target:
            apply_edit(
                "bug-load",
                [
                    document_edit(
                        target, 0, [{"range": range_of(0, 0), "newText": ""}]
                    )
                ],
            )
    elif MODE == "partial-invalid":
        apply_edit(
            "bug-partial",
            [
                document_edit(
                    uri, version, [{"range": range_of(0, 0), "newText": "X"}]
                ),
                document_edit(
                    uri,
                    version,
                    [
                        {
                            "range": {
                                "start": {"line": 99, "character": 0},
                                "end": {"line": 99, "character": 1},
                            },
                            "newText": "Z",
                        }
                    ],
                ),
            ],
        )
    elif MODE == "nul-uri":
        target = path_to_uri(os.path.join(EXTRA, "nul%00name.txt"))
        apply_edit(
            "bug-nul",
            [document_edit(target, 0, [{"range": range_of(0, 0), "newText": "X"}])],
        )
    elif MODE == "many-uris":
        changes = {
            path_to_uri(os.path.join(EXTRA, "doc-%05d.txt" % index)): [
                {"range": range_of(0, 0), "newText": ""}
            ]
            for index in range(COUNT)
        }
        apply_changes("bug-many", changes)
    elif MODE == "dup-buffer":
        alias = uri.replace("/work/", "/work/../work/")
        log("ALIAS", alias)
        apply_edit(
            "bug-dup",
            [
                document_edit(
                    uri, version, [{"range": range_of(0, 1), "newText": "A"}]
                ),
                document_edit(
                    alias, 0, [{"range": range_of(5, 6), "newText": "Z"}]
                ),
            ],
        )
    elif MODE == "deep" and not DEEP_SENT:
        DEEP_SENT = True
        node = {
            "name": "leaf",
            "kind": 12,
            "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
        }
        for _ in range(300):
            node = {
                "name": "n",
                "kind": 12,
                "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
                "children": [node],
            }
        write_message({"jsonrpc": "2.0", "id": "bug-deep", "result": [node]})


CAPABILITIES = {
    "positionEncoding": "utf-16",
    "textDocumentSync": {"change": 2, "save": {"includeText": True}},
    "documentSymbolProvider": True,
    "foldingRangeProvider": True,
    "definitionProvider": True,
}


def main():
    log("START mode", MODE)
    while True:
        message = read_message()
        if message is None:
            log("EOF")
            return
        if "method" not in message:
            log("RESPONSE", json.dumps(message, sort_keys=True)[:300])
            continue
        method = message.get("method")
        log("REQ", method)
        if method == "initialize":
            if MODE == "silent":
                continue
            reply(message["id"], {"capabilities": CAPABILITIES})
            if MODE == "no-read":
                time.sleep(15)
                return
        elif method == "initialized":
            if MODE == "exit-after-init":
                sys.stderr.write("dying on purpose\n")
                sys.stderr.flush()
                log("EXITING")
                sys.exit(3)
            continue
        elif method == "textDocument/didOpen":
            document = message["params"]["textDocument"]
            text = document.get("text", "")
            log("TEXT", repr(text)[:80])
            if MODE == "bomb":
                sys.stdout.buffer.write(b"Content-Length: 100000000000\r\n\r\n")
                sys.stdout.buffer.flush()
                return
            on_open(document["uri"], document.get("version", 0), text)
        elif method == "textDocument/didSave":
            log("TEXT", repr(message["params"].get("text", ""))[:80])
        elif method == "textDocument/definition":
            if MODE == "definition-outside":
                write_message(
                    {
                        "jsonrpc": "2.0",
                        "id": message["id"],
                        "result": {"uri": path_to_uri(EXTRA), "range": range_of(0, 1)},
                    }
                )
            else:
                reply(message["id"], None)
        elif method == "textDocument/foldingRange":
            write_message(
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": (
                        [
                            {"startLine": 0, "endLine": 18446744073709551615},
                            {"startLine": 5, "endLine": 2},
                        ]
                        if MODE == "foldhuge"
                        else [{"startLine": 5, "endLine": 6}]
                        if MODE == "vfold"
                        else [{"startLine": 0, "endLine": 1}]
                    ),
                }
            )
        elif method == "textDocument/documentSymbol":
            reply(message["id"], [])
        elif method == "shutdown":
            reply(message["id"], None)
        elif method == "exit":
            return
        elif "id" in message:
            reply(message["id"], None)


if __name__ == "__main__":
    main()
