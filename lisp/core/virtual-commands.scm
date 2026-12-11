;;; virtual-commands.scm --- interactive authoring commands for virtual spans.
;;;
;;; These commands are intentionally thin policy over the virtual primitives:
;;; they decide whether to create, materialize, remove or navigate a span.

(require "util.scm")
(require "vars.scm")
(require "buffer.scm")
(require "messages.scm")
(require "minibuffer.scm")
(require "virtuals.scm")

(define (virtual-command-rows buffer)
  (vector->list (virtual-spans buffer)))

(define (virtual-command-span-at-point buffer)
  (let ((region (point-region buffer)))
    (if region
        region
        (let ((span (virtual-span-at buffer (point))))
          (if span
              span
              (if (> (point) 0)
                  (virtual-span-at buffer (- (point) 1))
                  #f))))))

(define (virtual-command-last rows)
  (if (null? (cdr rows))
      (car rows)
      (virtual-command-last (cdr rows))))

(define (virtual-command-goto buffer row)
  (let ((id (vector-ref row 0))
        (start (vector-ref row 1))
        (enterable (vector-ref row 3)))
    (if enterable
        (set-point-region! buffer start id)
        (goto-char start))))

(define (virtual-command-overlaps? buffer start end)
  (any (lambda (row)
         (and (< (vector-ref row 1) end)
              (> (vector-ref row 2) start)))
       (virtual-command-rows buffer)))

(define (insert-virtual-text text)
  (let ((buffer (current-buffer)))
    (if (string=? text "")
        (message "Virtual text is empty")
        (let* ((at (point))
               (id (virtual-insert buffer at text "virtual" #t #t)))
          (set-point-region! buffer (+ at (string-length text)) id)
          id))))

(define (insert-virtual-content)
  (let ((buffer (current-buffer)))
    (if (not (buffer-virtual-writable? buffer))
        (message (buffer-protection-message buffer))
        (let ((text (read-from-minibuffer "Virtual text: " "")))
          (if (string=? text "")
              (message "Cancelled")
              (insert-virtual-text text))))))

;; Turn the active selection, or the current line, into a Replace span that
;; displays the same text. Source text does not change until it is realized.
(define (virtualize-region)
  (let* ((buffer (current-buffer))
         (point (point)))
    (cond
      ((not (buffer-virtual-writable? buffer))
       (message (buffer-protection-message buffer)))
      ((point-region buffer)
       (message "Point is already in virtual content"))
      (else
       (let ((bounds (if (mark)
                         (let ((selection (%selection-region buffer)))
                           (if selection
                               #f
                               (region)))
                         (region-line-bounds buffer point #f))))
         (if (not bounds)
             (message "Selection is already virtual")
             (let ((start (car bounds))
                   (end (car (cdr bounds))))
               (cond
                 ((>= start end)
                  (message "Region is empty"))
                 ((virtual-command-overlaps? buffer start end)
                  (message "Region contains virtual content"))
                 (else
                  (let ((source-start (source-pos buffer start))
                        (source-end (source-pos buffer end)))
                    (if (or (not (number? source-start))
                            (not (number? source-end)))
                        (message "Region is not real text")
                        (let ((id (virtual-replace
                                   buffer
                                   source-start
                                   source-end
                                   (buffer-substring start end)
                                   "virtual"
                                   #t
                                   #t)))
                          (set-point-region! buffer point id)
                          (message "Virtualized")))))))))))))

;; Accept the current display text into the real source, then drop the span.
(define (realize-virtual-region)
  (let* ((buffer (current-buffer))
         (id (virtual-command-span-at-point buffer)))
    (cond
      ((not id)
       (message "No virtual content at point"))
      ((not (buffer-source-writable? buffer))
       (message (buffer-protection-message buffer)))
      (else
       (let* ((range (virtual-range buffer id))
              (start (vector-ref range 0))
              (end (vector-ref range 1))
              (text (virtual-text buffer id))
              (source-start (source-pos buffer start))
              (source-end (source-pos buffer end)))
         (if (or (not (number? source-start))
                 (not (number? source-end)))
             (message "Cannot realize this virtual region")
             (let ((hidden-length (- source-end source-start)))
               (virtual-remove buffer id)
               (cond
                 ((> hidden-length 0)
                  (let ((hidden (buffer-substring start (+ start hidden-length))))
                    (if (string=? hidden text)
                        #f
                        (begin
                          (%delete-region! buffer start (+ start hidden-length) #f)
                          (%insert-region! buffer start text #f)))))
                 ((not (string=? text ""))
                  (%insert-region! buffer start text #f))
                 (else #f))
               (goto-char (+ start (string-length text)))
               (message "Realized"))))))))

(define (delete-virtual-region)
  (let* ((buffer (current-buffer))
         (id (virtual-command-span-at-point buffer)))
    (cond
      ((not (buffer-virtual-writable? buffer))
       (message (buffer-protection-message buffer)))
      ((not id)
       (message "No virtual content at point"))
      (else
       (virtual-remove buffer id)
       (message "Removed virtual content")))))

(define (toggle-virtual-region)
  (let ((buffer (current-buffer)))
    (if (virtual-command-span-at-point buffer)
        (realize-virtual-region)
        (virtualize-region))))

(define (next-virtual-region)
  (let* ((buffer (current-buffer))
         (rows (virtual-command-rows buffer))
         (point (point))
         (current (virtual-command-span-at-point buffer)))
    (if (null? rows)
        (message "No virtual content")
        (let ((candidates
               (filter (lambda (row)
                         (and (>= (vector-ref row 1) point)
                              (or (not current)
                                  (not (= (vector-ref row 0) current)))))
                       rows)))
          (virtual-command-goto
           buffer
           (if (null? candidates) (car rows) (car candidates)))))))

(define (previous-virtual-region)
  (let* ((buffer (current-buffer))
         (rows (virtual-command-rows buffer))
         (point (point))
         (current (virtual-command-span-at-point buffer)))
    (if (null? rows)
        (message "No virtual content")
        (let ((candidates
               (filter (lambda (row)
                         (and (<= (vector-ref row 1) point)
                              (or (not current)
                                  (not (= (vector-ref row 0) current)))))
                       rows)))
          (virtual-command-goto
           buffer
           (if (null? candidates)
               (virtual-command-last rows)
               (virtual-command-last candidates)))))))

(register-command! 'insert-virtual-content
                   "Insert editable virtual content at point."
                   insert-virtual-content)
(register-command! 'virtualize-region
                   "Turn the selection or current line into virtual content."
                   virtualize-region)
(register-command! 'realize-virtual-region
                   "Write the virtual content at point into real text."
                   realize-virtual-region)
(register-command! 'delete-virtual-region
                   "Remove the virtual content at point."
                   delete-virtual-region)
(register-command! 'toggle-virtual-region
                   "Virtualize real text or realize virtual text at point."
                   toggle-virtual-region)
(register-command! 'next-virtual-region
                   "Jump to the next virtual region."
                   next-virtual-region)
(register-command! 'previous-virtual-region
                   "Jump to the previous virtual region."
                   previous-virtual-region)

(provide delete-virtual-region insert-virtual-content insert-virtual-text
         next-virtual-region previous-virtual-region realize-virtual-region
         toggle-virtual-region virtualize-region)
