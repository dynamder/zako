;;; minibuffer.scm --- the prompt event loop and completion entry points.

(require "util.scm")
(require "messages.scm")
(require "events.scm")
(require "completion.scm")

(define (minibuffer-show! prompt input)
  (let* ((text (string-append prompt input))
         (buffer (%minibuffer-buffer))
         (prompt-length (string-length prompt)))
    (%set-minibuffer-content! text)
    (if (> (string-length text) 0)
        (%overlay-add buffer 0 (string-length text) "minibuffer")
        #f)
    (if (> prompt-length 0)
        (%overlay-add buffer 0 prompt-length "minibuffer-prompt")
        #f)
    (%set-minibuffer-active! #t)))

(define (set-minibuffer! active prompt input)
  (if active
      (minibuffer-show! prompt input)
      (%set-minibuffer-content! "")))

(define (minibuffer-finish)
  (%set-minibuffer-content! ""))

(define (minibuffer-completion-candidates text table)
  (filter (lambda (candidate) (string-prefix? text candidate)) table))

(define (minibuffer-complete text table)
  (if (null? table)
      text
      (let ((candidates (minibuffer-completion-candidates text table)))
        (cond
          ((null? candidates) (message "No match") text)
          ((null? (cdr candidates)) (car candidates))
          (else
            (let ((prefix (common-prefix candidates)))
              (if (string=? prefix text)
                  (begin (message "Incomplete") text)
                  prefix)))))))

(define (minibuffer-loop prompt initial provider completing?)
  (set-minibuffer! #t prompt initial)
  (let ((carrier (completion-carrier))
        (session-box (box #f))
        (state-box (box #f)))
    (let* ((refresh!
            (lambda (next-state)
             (set-box! state-box next-state)
             (set-minibuffer! #t prompt (completion-state-input next-state))
             (let ((session (unbox session-box)))
               (if session
                   (completion-carrier-update carrier next-state session)
                   #f))))
          (show!
           (lambda (next-state)
             (set-box! state-box next-state)
             (set-minibuffer! #t prompt (completion-state-input next-state))
             (let ((session (unbox session-box)))
               (if session
                   (completion-carrier-update carrier next-state session)
                   (let ((created (completion-carrier-open carrier next-state)))
                     (set-box! session-box created)
                     (completion-carrier-render carrier next-state created))))))
          (close!
           (lambda ()
             (let ((session (unbox session-box)))
               (if session
                   (begin
                     (set-box! session-box #f)
                     (completion-carrier-close carrier session))
                   #f))))
          (finish!
           (lambda ()
             (close!)
             (minibuffer-finish)))
          (outcome
           (with-handler
             (lambda (error) (cons 'error error))
             (begin
               (set-box! state-box
                         (make-completion-state prompt provider initial completing?))
               (cons 'value
                     (let loop ((state (unbox state-box)))
                       (let* ((event (next-event))
                              (kind (vector-ref event 0)))
                         (cond
                           ((string=? kind "key")
                            (if (key-triggers-command? event)
                                (let* ((key (vector-ref event 1))
                                       (result (completion-handle-key state key))
                                       (status (completion-result-status result))
                                       (next (completion-result-state result))
                                       (note (completion-result-message result)))
                                  (cond
                                    ((eq? status 'cancel) (error "Quit"))
                                    ((eq? status 'accept)
                                     (let ((value (completion-accept-value next))
                                           (text (completion-accept-text next)))
                                       (minibuffer-record-history! prompt text)
                                       value))
                                    (else
                                     (if (string=? note "") #f (message note))
                                     (if (eq? status 'show)
                                         (show! next)
                                         (refresh! next))
                                     (loop next))))
                                (loop state)))
                           ((string=? kind "paste")
                            (let* ((text (string-append (completion-state-input state)
                                                        (vector-ref event 1)))
                                   (next (completion-state-replace-input state text -1 text)))
                              (refresh! next)
                              (loop next)))
                           ((string=? kind "resize")
                            (%resize-frame! (vector-ref event 1) (vector-ref event 2))
                            (if (unbox session-box) (refresh! state) #f)
                            (loop state))
                           ((string=? kind "quit") (error "Quit"))
                           (else (loop state))))))))))
      (finish!)
      (if (eq? (car outcome) 'error)
          (raise-error (cdr outcome))
          (cdr outcome)))))

(define (read-from-minibuffer prompt initial)
  (minibuffer-loop prompt initial (completion-static-provider '()) #f))

(define (completing-read prompt initial table)
  (minibuffer-loop prompt initial
                   (completion-static-provider (completion-items-from-strings table))
                   #t))

(define (completing-read-provider prompt initial provider)
  (minibuffer-loop prompt initial provider #t))

(define (minibuffer-window) (%minibuffer-window))
(define (minibuffer-buffer) (%minibuffer-buffer))
(define (minibuffer-height) (%minibuffer-height))
(define (set-minibuffer-height! height) (%set-minibuffer-height! height))
(define (minibuffer-content) (%minibuffer-content))
(define (set-minibuffer-content! text) (%set-minibuffer-content! text))
(define (set-minibuffer-active! active) (%set-minibuffer-active! active))

(provide
  completing-read completing-read-provider minibuffer-buffer minibuffer-complete
  minibuffer-content minibuffer-finish minibuffer-height minibuffer-window
  read-from-minibuffer set-minibuffer-active! set-minibuffer-content!
  set-minibuffer-height!)
