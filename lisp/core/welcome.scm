;;; welcome.scm --- the startup welcome page and its documentation pointers.

(require "util.scm")
(require "vars.scm")
(require "messages.scm")
(require "hooks.scm")
(require "keymap.scm")
(require "buffer.scm")
(require "modes.scm")
(require "doc.scm")

(define *welcome-page-enabled* (box #t))
(define *welcome-return* #f)

(define (welcome-page-enabled?) (unbox *welcome-page-enabled*))

(define (set-welcome-page-enabled! value)
  (set-box! *welcome-page-enabled* (if value #t #f))
  (welcome-page-enabled?))

(define (welcome-buffer?)
  (string=? (buffer-name (current-buffer)) "*Welcome*"))

(define (welcome-live-buffer? buffer)
  (if (member buffer (buffer-list)) #t #f))

(define (welcome-text)
  (string-append
    "欢迎使用 zako！\n\n"
    "内置文档从这些入口打开：\n"
    "  手册          C-c h i（或在本页按 i）\n"
    "    完整参考资料：原语、命令、Scheme API、功能指南与实现说明\n"
    "  新手教程      C-c h t（或按 t）\n"
    "    从打开文件到扩展 zako，按 PageDown/PageUp 翻页\n"
    "  Steel Scheme 入门  C-c h s（或按 s）\n"
    "    面向没学过 Lisp 的读者，边读边在页内求值\n"
    "  帮助总览      F1\n"
    "    C-c h f 查命令  C-c h k 查按键  C-c h a 搜命令  C-c h b 键位表\n\n"
    "常用操作：\n"
    "  C-x C-f 打开文件    C-x b 切换 buffer    M-x 执行命令\n"
    "  C-x C-e 在 *scratch* 里求值 Scheme    C-x C-c 退出\n\n"
    "内置文档由 docs/ 下的 Markdown 生成；改完运行 cargo xtask docs。\n"
    "本页按 q 返回。若不想在启动时看到欢迎页，在用户 init.scm 中写：\n"
    "  (set-welcome-page-enabled! #f)\n"
    "之后无参数启动会停在 *scratch*。\n"))

(define (welcome-mode)
  (set-major-mode! 'welcome-mode "Welcome")
  (use-local-map welcome-mode-map)
  (run-hooks 'after-change-major-mode-hook))

(define (welcome-open)
  (if (not (welcome-buffer?))
      (set! *welcome-return* (cons (current-buffer) (point)))
      #f)
  (let ((buffer (or (find-buffer "*Welcome*")
                    (get-buffer-create "*Welcome*"))))
    (set-buffer buffer)
    (set-buffer-edit-mode! buffer 'writable)
    (set-buffer-text! buffer "")
    (insert (welcome-text))
    (welcome-mode)
    (set-buffer-modified! buffer #f)
    (set-buffer-edit-mode! buffer 'locked)
    (goto-char 0)
    (message "Welcome to zako")
    buffer))

(define (welcome-quit)
  (let ((return *welcome-return*)
        (welcome (find-buffer "*Welcome*")))
    (set! *welcome-return* #f)
    (cond
      ((and return (welcome-live-buffer? (car return)))
       (set-buffer (car return))
       (goto-char (cdr return)))
      (return
       (set-buffer (or (find-buffer "*scratch*")
                       (get-buffer-create "*scratch*"))))
      (else #f))
    (if (and welcome (not (welcome-buffer?)))
        (kill-buffer-object welcome)
        #f)
    (message "Quit")))

(define welcome-mode-map (make-keymap))
(define-key welcome-mode-map (kbd "i") 'doc-open-manual)
(define-key welcome-mode-map (kbd "t") 'tutorial-open)
(define-key welcome-mode-map (kbd "s") 'scheme-tutorial-open)
(define-key welcome-mode-map (kbd "?") 'help-for-help)
(define-key welcome-mode-map (kbd "q") 'welcome-quit)

(register-command! 'welcome-open "Open the welcome page." welcome-open)
(register-command! 'welcome-quit "Close the welcome page and return." welcome-quit)

(provide
  set-welcome-page-enabled! welcome-buffer? welcome-mode welcome-open
  welcome-page-enabled? welcome-quit)
