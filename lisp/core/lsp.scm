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
                  (%lsp-start))))
    (message (string-append "LSP: " status))))

(define (lsp-stop)
  (message (string-append "LSP: " (%lsp-stop))))

(define (lsp-status)
  (message (string-append "LSP: " (%lsp-status))))

(define (lsp-goto-definition)
  (let ((target (with-handler
                  (lambda (error) (vector))
                  (%lsp-definition (current-buffer) (point)))))
    (if (= (vector-length target) 0)
        (message "No definition")
        (begin
          (set-buffer (vector-ref target 0))
          (set-auto-mode)
          (goto-char (vector-ref target 1))
          (message "Definition")))))

(define (lsp-hover)
  (let ((text (with-handler
                (lambda (error) (string-append "LSP error: " (value->string error)))
                (%lsp-hover (current-buffer) (point)))))
    (if (string=? text "")
        (message "No hover information")
        (message text))))

(define (lsp-show-diagnostics)
  (message (string-append "Diagnostics: "
                          (number->string (%lsp-diagnostics-count (current-buffer))))))

(register-command! 'lsp-start "Start the language server for this project." lsp-start)
(register-command! 'lsp-stop "Stop the language server." lsp-stop)
(register-command! 'lsp-status "Show the language server status." lsp-status)
(register-command! 'lsp-goto-definition "Jump to the definition at point." lsp-goto-definition)
(register-command! 'lsp-hover "Show hover information at point." lsp-hover)
(register-command! 'lsp-show-diagnostics "Show the diagnostic count for this buffer."
                   lsp-show-diagnostics)

(provide
  lsp-goto-definition lsp-hover lsp-show-diagnostics
  lsp-start lsp-status lsp-stop)
