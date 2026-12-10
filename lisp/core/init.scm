;;; init.scm --- default key bindings and startup state.

(require "util.scm")
(require "faces.scm")
(require "vars.scm")
(require "messages.scm")
(require "events.scm")
(require "hooks.scm")
(require "keymap.scm")
(require "buffer.scm")
(require "window.scm")
(require "undo.scm")
(require "files.scm")
(require "modes.scm")
(require "minibuffer.scm")
(require "kill-ring.scm")
(require "commands.scm")
(require "isearch.scm")
(require "query-replace.scm")
(require "tasks.scm")
(require "state.scm")
(require "scm.scm")
(require "command-loop.scm")

(define (install-default-keymap)
  (keymap-clear! global-map)
  (set-key-prefix! '())

  ;; Movement
  (define-key global-map (kbd "C-f") 'forward-char)
  (define-key global-map (kbd "C-b") 'backward-char)
  (define-key global-map (kbd "C-n") 'next-line)
  (define-key global-map (kbd "C-p") 'previous-line)
  ;; Terminals without mouse capture translate the wheel into arrow keys, so
  ;; the arrows must move like C-n/C-p/C-f/C-b instead of echoing "undefined".
  (define-key global-map (kbd "Down") 'next-line)
  (define-key global-map (kbd "Up") 'previous-line)
  (define-key global-map (kbd "Right") 'forward-char)
  (define-key global-map (kbd "Left") 'backward-char)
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
  (define-key global-map (kbd "M-Backspace") 'backward-kill-word)
  ;; Some terminals send ^H for the Backspace key; accept it as the same
  ;; action instead of leaving those users unable to delete backwards.
  (define-key global-map (kbd "C-h") 'delete-backward-char)
  (define-key global-map (kbd "Enter") 'newline)
  (define-key global-map (kbd "C-j") 'newline-and-indent)
  (define-key global-map (kbd "Tab") 'indent-for-tab-command)
  (define-key global-map (kbd "C-k") 'kill-line)
  (define-key global-map (kbd "M-d") 'kill-word)
  (define-key global-map (kbd "C-@") 'set-mark-command)
  (define-key global-map (kbd "C-w") 'kill-region)
  (define-key global-map (kbd "M-w") 'copy-region)
  (define-key global-map (kbd "C-y") 'yank)
  (define-key global-map (kbd "M-y") 'yank-pop)

  ;; Files and buffers
  (define-key global-map (kbd "C-x C-f") 'find-file)
  (define-key global-map (kbd "C-x C-s") 'save-buffer)
  (define-key global-map (kbd "C-x C-w") 'write-file)
  (define-key global-map (kbd "C-x i") 'insert-file)
  (define-key global-map (kbd "C-x C-c") 'save-buffers-and-quit)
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

  ;; Search
  (define-key global-map (kbd "C-s") 'isearch-forward)
  (define-key global-map (kbd "C-r") 'isearch-backward)
  (define-key global-map (kbd "C-M-s") 'isearch-forward-regexp)
  (define-key global-map (kbd "C-M-r") 'isearch-backward-regexp)
  (define-key global-map (kbd "M-%") 'query-replace)
  (define-key global-map (kbd "C-M-%") 'query-replace-regexp)

  ;; Misc
  (define-key global-map (kbd "M-x") 'execute-extended-command)
  (define-key global-map (kbd "M-.") 'lsp-goto-definition)
  (define-key global-map (kbd "C-g") 'keyboard-quit)
  (define-key global-map (kbd "Esc") 'keyboard-quit))

(define (zako-init)
  (set-running! #t)
  (install-default-keymap)
  (if (buffer-file-name (current-buffer))
      (set-auto-mode)
      (scm-mode))
  (refresh-modelines)
  (message "zako 0.1  C-x C-f open  C-x C-s save  C-x C-c quit  M-x commands"))

(zako-init)
