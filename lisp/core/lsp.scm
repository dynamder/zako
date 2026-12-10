;;; lsp.scm --- language server commands.
;;; The session and the protocol live in Rust; these commands only decide when
;;; to start it and what to do with the answers.

(require "util.scm")
(require "vars.scm")
(require "messages.scm")
(require "buffer.scm")

(define (lsp-start)
  (let ((status (with-handler
                  (lambda (error) (string-append "error: " (value->string error)))
                  (%lsp-start (current-buffer)))))
    (message (string-append "LSP: " status))))

(define (lsp-stop)
  (message (string-append "LSP: " (%lsp-stop))))

(define (lsp-status)
  (message (string-append "LSP: " (%lsp-status))))

(define (lsp-capabilities)
  (let ((value (with-handler
                 (lambda (error) (vector "error" (value->string error)))
                 (%lsp-capabilities (current-buffer)))))
    (if (and (> (vector-length value) 0) (string=? (vector-ref value 0) "error"))
        (message (vector-ref value 1))
        (message (string-append "LSP: encoding=" (vector-ref value 0)
                                " save=" (if (vector-ref value 1) "yes" "no")
                                " hover=" (if (vector-ref value 2) "yes" "no")
                                " definition=" (if (vector-ref value 3) "yes" "no"))))))

;; Generic request: METHOD plus a JSON params string. This is the extension
;; point that keeps Rust from growing one native per LSP method.
(define (lsp-request method params)
  (let ((result (with-handler
                  (lambda (error) (vector "error" (value->string error)))
                  (%task-await (%lsp-request (current-buffer) method params)))))
    (cond
      ((= (vector-length result) 2)
       (message (string-append "LSP error: " (vector-ref result 1))))
      ((and (> (vector-length result) 1) (string=? (vector-ref result 1) "error"))
       (message (string-append "LSP error: " (vector-ref result 2))))
      (else
       (message (vector-ref result 2))))
    result))

;; Both commands run the request on a task thread and await it. The await does
;; not consume input, and C-g aborts it, so a slow server no longer freezes the
;; editor without an escape.
(define (await-lsp kind)
  (with-handler
    (lambda (error) (vector kind "error" (value->string error)))
    (%task-await (%task-spawn-lsp kind (current-buffer) (point)))))

(define (lsp-goto-definition)
  (let ((result (await-lsp "definition")))
    (let ((status (vector-ref result 1)))
      (cond
        ((string=? status "ok")
         (set-buffer (vector-ref result 2))
         (set-auto-mode)
         (goto-char (vector-ref result 3))
         (message "Definition"))
        ((string=? status "none") (message "No definition"))
        ((string=? status "cancelled") (message "Definition cancelled"))
        (else (message (string-append "LSP error: " (vector-ref result 2))))))))

(define (lsp-hover)
  (let ((result (await-lsp "hover")))
    (let ((status (vector-ref result 1)))
      (cond
        ((string=? status "ok")
         (let ((text (vector-ref result 2)))
           (if (string=? text "")
               (message "No hover information")
               (message text))))
        ((string=? status "cancelled") (message "Hover cancelled"))
        (else (message (string-append "LSP error: " (vector-ref result 2))))))))

(define (lsp-show-diagnostics)
  (message (string-append "Diagnostics: "
                          (number->string (%buffer-diagnostics-count (current-buffer))))))

(register-command! 'lsp-start "Start the language server for this project." lsp-start)
(register-command! 'lsp-stop "Stop the language server." lsp-stop)
(register-command! 'lsp-status "Show the language server status." lsp-status)
(register-command! 'lsp-capabilities "Show negotiated server capabilities." lsp-capabilities)
(register-command! 'lsp-request "Send a generic LSP request (method, JSON params)." lsp-request)
(register-command! 'lsp-goto-definition "Jump to the definition at point." lsp-goto-definition)
(register-command! 'lsp-hover "Show hover information at point." lsp-hover)
(register-command! 'lsp-show-diagnostics "Show the diagnostic count for this buffer."
                   lsp-show-diagnostics)

(provide
  lsp-capabilities lsp-goto-definition lsp-hover lsp-request lsp-show-diagnostics
  lsp-start lsp-status lsp-stop)
