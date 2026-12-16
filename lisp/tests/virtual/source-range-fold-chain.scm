;;; %virtual-source-range reports the hidden source range even when a pure fold
;;; shares the display gap before a Replace span.

(test-start "source-range-fold-chain")

(let ((buffer (%buffer-create "source-range-fold-chain")))
  (set-buffer buffer)
  (%buffer-set-text! buffer "X(b c)")
  (let* ((replace (virtual-replace buffer 1 6 "…" "" #f #t))
         (fold (virtual-replace buffer 0 1 "" "" #f #t)))
    (check "fold display" "…" (buffer-text buffer))
    (check "fold source" "X(b c)" (source-text buffer))
    (check "replace source range" (vector 1 6)
           (virtual-source-range buffer replace))
    (check "fold source range" (vector 0 1)
           (virtual-source-range buffer fold))
    (check "replace display range" (vector 0 1)
           (virtual-range buffer replace)))
  (kill-buffer-object buffer))

(let ((buffer (%buffer-create "source-range-fold-chain-kill")))
  (set-buffer buffer)
  (%buffer-set-text! buffer "x(b c)")
  (scm-mode)
  (virtual-replace buffer 1 6 "…" "" #f #t)
  (virtual-replace buffer 0 1 "" "" #f #t)
  (goto-char 0)
  (kill-sexp)
  (check "kill-sexp with trailing replace kills only the symbol"
         "Killed sexp"
         (current-message))
  (check "kill ring contains the symbol" "x" (kill-ring-ref 0))
  (check "display keeps the replace stand-in" "…" (buffer-text buffer))
  (check "source keeps the trailing form" "(b c)" (source-text buffer))
  (check "replace span survives" 1 (vector-length (virtual-spans buffer)))
  (kill-buffer-object buffer))
