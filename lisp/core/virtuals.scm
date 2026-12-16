;;; virtuals.scm --- thin wrappers over the virtual-content primitives.
;;;
;;; Positions are display char indices unless a name says source-. A region is
;;; #f (real text) or a virtual span id. Provider operations do not modify the
;;; persisted source and do not enter undo.

(require "util.scm")

(define (virtual-insert buffer at text face editable enterable)
  (%virtual-insert buffer at text face editable enterable))

(define (virtual-replace buffer source-start source-end text face editable enterable)
  (%virtual-replace buffer source-start source-end text face editable enterable))

(define (virtual-remove buffer id)
  (%virtual-remove buffer id))

(define (virtual-policy! buffer id editable enterable)
  (%virtual-policy! buffer id editable enterable))

(define (virtual-text buffer id)
  (%virtual-text buffer id))

(define (virtual-range buffer id)
  (%virtual-range buffer id))

(define (virtual-span-at buffer pos)
  (%virtual-span-at buffer pos))

(define (virtual-spans buffer)
  (%virtual-spans buffer))

(define (virtual-source-range buffer id)
  (%virtual-source-range buffer id))

(define (source-text buffer)
  (%source-text buffer))

(define (source-line-range buffer line)
  (%source-line-range buffer line))

(define (source-pos buffer display-pos)
  (%source-pos buffer display-pos))

(define (display-pos buffer source-pos)
  (%display-pos buffer source-pos))

(define (point-region buffer)
  (%point-region buffer))

(define (set-point-region! buffer pos region)
  (%set-point-region! buffer pos region))

(define (toggle-point-region! buffer)
  (%toggle-point-region! buffer))

(define (buffer-mark-region buffer)
  (%buffer-mark-region buffer))

(define (selection-region buffer)
  (%selection-region buffer))

(define (region-substring buffer start end region)
  (%region-substring buffer start end region))

(define (region-line-bounds buffer pos region)
  (let ((v (%region-line-bounds buffer pos region)))
    (list (vector-ref v 0) (vector-ref v 1))))

(define (region-end buffer region)
  (%region-end buffer region))

(define (delete-region-in buffer start end region)
  (%delete-region! buffer start end region))

(define (delete-region-exact-in buffer start end region)
  (%delete-region-exact! buffer start end region))

(define (insert-region buffer pos text region)
  (%insert-region! buffer pos text region))

(provide
  buffer-mark-region delete-region-exact-in delete-region-in display-pos insert-region point-region
  region-end region-line-bounds region-substring selection-region
  set-point-region! source-line-range source-pos source-text toggle-point-region!
  virtual-insert virtual-policy! virtual-range virtual-remove virtual-source-range
  virtual-span-at virtual-spans virtual-text virtual-replace)
