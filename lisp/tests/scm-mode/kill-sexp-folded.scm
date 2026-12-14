;;; kill-sexp rejects folded and virtual-content ranges instead of claiming a
;;; kill that deleted nothing, and a failed kill does not arm the kill chain.

(test-start "kill-sexp-folded")

(let ((buffer (get-buffer-create "kill-sexp-folded")))
  (set-buffer buffer)
  (scm-mode)
  (insert "(foo) tail")
  (let ((id (virtual-replace buffer 0 5 "…" "fold" #f #t)))
    (goto-char 0)
    (kill-new "KEEP")
    (let ((display-before (buffer-text buffer))
          (source-before (source-text buffer))
          (ring-before (kill-ring)))
      (check "folded kill-sexp reports virtual content"
             "Region crosses virtual content"
             (with-handler (lambda (error) (value->string error)) (kill-sexp)))
      (check "failed folded kill-sexp leaves display" display-before (buffer-text buffer))
      (check "failed folded kill-sexp leaves source" source-before (source-text buffer))
      (check "failed folded kill-sexp leaves ring" ring-before (kill-ring))
      (check "failed folded kill-sexp leaves point" 0 (point))
      (check "failed folded kill-sexp leaves region" #f (point-region buffer))
      (check "span is unchanged" (vector 0 1) (virtual-range buffer id)))
    (run-command 'kill-sexp)
    (check "folded kill-sexp command reports error"
           #t
           (string-prefix? "Error: Region crosses virtual content"
                           (current-message)))
    (run-command 'kill-line)
    (check "next kill starts a fresh ring entry" " tail" (kill-ring-ref 0))
    (kill-buffer-object buffer)))

(let ((buffer (get-buffer-create "kill-sexp-zero-fold")))
  (set-buffer buffer)
  (scm-mode)
  (insert "(foo) tail")
  (virtual-replace buffer 0 5 "" "fold" #f #t)
  (goto-char 0)
  (kill-new "KEEP")
  (let ((ring-before (kill-ring))
        (message-before (current-message)))
    (check "zero-width fold kill-sexp reports virtual content"
           "Region crosses virtual content"
           (with-handler (lambda (error) (value->string error)) (kill-sexp)))
    (check "zero-width fold kill-sexp leaves display" " tail" (buffer-text buffer))
    (check "zero-width fold kill-sexp leaves source" "(foo) tail" (source-text buffer))
    (check "zero-width fold kill-sexp leaves ring" ring-before (kill-ring))
    (check "zero-width fold kill-sexp leaves message" message-before (current-message)))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "kill-sexp-insert-span")))
  (set-buffer buffer)
  (scm-mode)
  (insert "(foo) tail")
  (virtual-insert buffer 2 "XY" "virtual" #t #t)
  (goto-char 0)
  (kill-new "KEEP")
  (let ((ring-before (kill-ring)))
    (check "insert span kill-sexp reports virtual content"
           "Region crosses virtual content"
           (with-handler (lambda (error) (value->string error)) (kill-sexp)))
    (check "insert span kill-sexp leaves display" "(fXYoo) tail" (buffer-text buffer))
    (check "insert span kill-sexp leaves source" "(foo) tail" (source-text buffer))
    (check "insert span kill-sexp leaves ring" ring-before (kill-ring)))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "kill-sexp-real")))
  (set-buffer buffer)
  (scm-mode)
  (insert "(foo) tail")
  (goto-char 0)
  (record-command! 'nothing)
  (kill-sexp)
  (check "real kill-sexp display" " tail" (buffer-text buffer))
  (check "real kill-sexp ring" "(foo)" (kill-ring-ref 0))
  (check "real kill-sexp message" "Killed sexp" (current-message))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "kill-sexp-empty-delete")))
  (set-buffer buffer)
  (insert "abc")
  (record-command! 'nothing)
  (check "empty kill-delete returns false"
         #f
         (kill-delete buffer 0 0 #f 'forward))
  (check "empty kill-delete does not arm the kill chain"
         'nothing
         (this-command))
  (kill-buffer-object buffer))
