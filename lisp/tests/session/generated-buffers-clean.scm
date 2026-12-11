;;; Generated help buffers must not look unsaved.

(help-for-help)
(check "help buffer is clean" #f (buffer-modified? (find-buffer "*Help*")))

(view-messages)
(check "messages buffer is clean" #f (buffer-modified? (find-buffer "*messages*")))

(doc-open-manual)
(check "manual buffer is clean" #f (buffer-modified? (find-buffer "*Manual*")))
