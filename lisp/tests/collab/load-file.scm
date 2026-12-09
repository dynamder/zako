;;; H3: load-file evaluates a Scheme file into the running engine.

(load-file "lisp/tests/fixtures/load-me.scm")

(check "loaded binding" 99 (eval 'session-loaded))
(check-echo "loaded echo" "Loaded lisp/tests/fixtures/load-me.scm")
