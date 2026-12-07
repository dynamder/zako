;;; init.scm --- default key bindings and startup state.

(define (install-default-keymap)
  (set! *global-keymap* '())
  (set! *key-prefix* '())

  ;; Movement
  (define-key global-map (kbd "C-f") 'forward-char)
  (define-key global-map (kbd "C-b") 'backward-char)
  (define-key global-map (kbd "C-n") 'next-line)
  (define-key global-map (kbd "C-p") 'previous-line)
  (define-key global-map (kbd "C-a") 'move-beginning-of-line)
  (define-key global-map (kbd "C-e") 'move-end-of-line)
  (define-key global-map (kbd "M-f") 'forward-word)
  (define-key global-map (kbd "M-b") 'backward-word)
  (define-key global-map (kbd "M-<") 'move-beginning-of-buffer)
  (define-key global-map (kbd "M->") 'move-end-of-buffer)
  (define-key global-map (kbd "C-v") 'scroll-up)
  (define-key global-map (kbd "M-v") 'scroll-down)
  (define-key global-map (kbd "C-l") 'recenter)

  ;; Editing
  (define-key global-map (kbd "C-d") 'delete-char)
  (define-key global-map (kbd "Backspace") 'delete-backward-char)
  (define-key global-map (kbd "C-m") 'newline-command)
  (define-key global-map (kbd "C-j") 'newline-command)
  (define-key global-map (kbd "C-i") 'indent-for-tab-command)
  (define-key global-map (kbd "C-k") 'kill-line)
  (define-key global-map (kbd "C-@") 'set-mark-command)
  (define-key global-map (kbd "C-w") 'kill-region)
  (define-key global-map (kbd "M-w") 'copy-region)
  (define-key global-map (kbd "C-y") 'yank)
  (define-key global-map (kbd "C-/") 'undo)
  (define-key global-map (kbd "C-_") 'undo)

  ;; Files and buffers
  (define-key global-map (kbd "C-x C-f") 'find-file)
  (define-key global-map (kbd "C-x C-s") 'save-buffer)
  (define-key global-map (kbd "C-x C-w") 'write-file)
  (define-key global-map (kbd "C-x i") 'insert-file)
  (define-key global-map (kbd "C-x C-c") 'save-buffers-kill-emacs)
  (define-key global-map (kbd "C-x b") 'switch-to-buffer)
  (define-key global-map (kbd "C-x k") 'kill-buffer)
  (define-key global-map (kbd "C-x C-e") 'eval-last-sexp)
  (define-key global-map (kbd "C-x u") 'undo)

  ;; Windows
  (define-key global-map (kbd "C-x 2") 'split-window-below)
  (define-key global-map (kbd "C-x 3") 'split-window-right)
  (define-key global-map (kbd "C-x o") 'other-window)
  (define-key global-map (kbd "C-x 0") 'delete-window)
  (define-key global-map (kbd "C-x 1") 'delete-other-windows)

  ;; Misc
  (define-key global-map (kbd "M-x") 'execute-extended-command)
  (define-key global-map (kbd "C-g") 'keyboard-quit)
  (define-key global-map (kbd "C-[") 'keyboard-quit))

(define (zako-init)
  (set! *running* #t)
  (install-default-keymap)
  (if (buffer-file-name (current-buffer))
      (set-auto-mode)
      (set-major-mode! 'fundamental-mode "Fundamental"))
  (message "zako 0.1  C-x C-f open  C-x C-s save  C-x C-c quit  M-x commands"))

(zako-init)
