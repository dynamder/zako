;;; H3: load-current-file loads the file visited by the current buffer.

(set-buffer (visit-file "lisp/tests/fixtures/load-me.scm"))
(load-current-file)

(check "loaded binding" 99 (eval 'session-loaded))
(check-echo-prefix "loaded echo" "Loaded ")
