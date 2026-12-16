;;; kill-sexp inside a virtual region reports that the position is not real
;;; text and never writes display placeholders into the kill ring.

(test-start "kill-sexp-virtual-region")

(let ((buffer (get-buffer-create "kill-sexp-virtual-replace")))
  (set-buffer buffer)
  (scm-mode)
  (insert "(foo) tail")
  (let ((id (virtual-replace buffer 0 5 "…" "fold" #t #t)))
    (set-point-region! buffer 0 id)
    (kill-new "KEEP")
    (let ((display-before (buffer-text buffer))
          (source-before (source-text buffer))
          (ring-before (kill-ring)))
      (check "virtual replace kill-sexp reports real text"
             "not in real text"
             (with-handler (lambda (error) (value->string error)) (kill-sexp)))
      (check "virtual replace kill-sexp leaves display" display-before (buffer-text buffer))
      (check "virtual replace kill-sexp leaves source" source-before (source-text buffer))
      (check "virtual replace kill-sexp leaves ring" ring-before (kill-ring))
      (check "virtual replace kill-sexp leaves point" 0 (point))
      (check "virtual replace kill-sexp leaves region" id (point-region buffer))
      (check "virtual replace span is unchanged" (vector 0 1) (virtual-range buffer id))))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "kill-sexp-virtual-insert")))
  (set-buffer buffer)
  (scm-mode)
  (insert " tail")
  (let ((id (virtual-insert buffer 0 "(foo)" "virtual" #t #t)))
    (set-point-region! buffer 0 id)
    (kill-new "KEEP")
    (let ((display-before (buffer-text buffer))
          (ring-before (kill-ring)))
      (check "virtual insert kill-sexp reports real text"
             "not in real text"
             (with-handler (lambda (error) (value->string error)) (kill-sexp)))
      (check "virtual insert kill-sexp leaves display" display-before (buffer-text buffer))
      (check "virtual insert kill-sexp leaves source" " tail" (source-text buffer))
      (check "virtual insert kill-sexp leaves ring" ring-before (kill-ring))
      (check "virtual insert kill-sexp leaves point" 0 (point))
      (check "virtual insert kill-sexp leaves region" id (point-region buffer))))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "kill-sexp-read-only-virtual")))
  (set-buffer buffer)
  (scm-mode)
  (insert "abc(def)ghi")
  (set-buffer-read-only! buffer #t)
  (let ((id (virtual-replace buffer 3 8 "(def)" "fold" #t #t)))
    (set-point-region! buffer 3 id)
    (kill-new "KEEP")
    (let ((ring-before (kill-ring)))
      (check "read-only virtual kill-sexp reports real text"
             "not in real text"
             (with-handler (lambda (error) (value->string error)) (kill-sexp)))
      (check "read-only virtual kill-sexp leaves source" "abc(def)ghi" (source-text buffer))
      (check "read-only virtual kill-sexp leaves ring" ring-before (kill-ring))
      (check "read-only virtual kill-sexp leaves point" 3 (point))
      (check "read-only virtual kill-sexp leaves region" id (point-region buffer))))
  (kill-buffer-object buffer))
