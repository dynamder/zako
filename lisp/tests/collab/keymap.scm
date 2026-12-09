;;; The global map binds the documented shortcuts to commands.

(check "find-file" 'find-file (lookup-key-exact "C-x C-f"))
(check "save-buffer" 'save-buffer (lookup-key-exact "C-x C-s"))
(check "save-buffers-and-quit" 'save-buffers-and-quit (lookup-key-exact "C-x C-c"))
(check "switch-to-buffer" 'switch-to-buffer (lookup-key-exact "C-x b"))
(check "execute-extended-command" 'execute-extended-command (lookup-key-exact "M-x"))
(check "undo" 'undo (lookup-key-exact "C-x u"))
