;;; File-path completion lists directory entries, keeps a trailing slash on
;;; directories and shares common-prefix completion.

(test-start "path-completion")
(define root "target/tests/completion-paths/")
(make-directory (string-append root "sub"))
(test-write (string-append root "alpha.scm") "a")
(test-write (string-append root "alpine.scm") "b")
(test-write (string-append root "sub/one.scm") "c")

(set-buffer (find-buffer "*scratch*"))
(define entries (map completion-item-label (file-path-candidates root)))
(check "directory candidate has trailing slash" #t
       (if (member (string-append root "sub/") entries) #t #f))
(check "file candidate listed" #t
       (if (member (string-append root "alpha.scm") entries) #t #f))

(define provider (file-path-completion-provider))
(define state (make-completion-state
               "File: " provider (string-append root "al") #t))
(check "path prefix candidates"
       (list (string-append root "alpha.scm")
             (string-append root "alpine.scm"))
       (map completion-item-label (completion-state-items state)))
(check "path common prefix" (string-append root "alp")
       (completion-common-prefix (completion-state-items state)))

(define tab-state (completion-result-state
                   (completion-handle-key state "Tab")))
(check "tab common prefix extends path" (string-append root "alp")
       (completion-state-input tab-state))

(define sub-state (make-completion-state
                   "File: " provider (string-append root "sub/") #t))
(check "nested directory lists contents"
       (list (string-append root "sub/one.scm"))
       (map completion-item-label (completion-state-items sub-state)))

(define dir-state (make-completion-state
                   "File: " provider (string-append root "su") #t))
(check "directory candidate selected by prefix"
       (list (string-append root "sub/"))
       (map completion-item-label (completion-state-items dir-state)))

(define missing-state (make-completion-state
                       "File: " provider (string-append root "missing/") #t))
(check "missing directory has no candidates" '()
       (completion-state-items missing-state))
