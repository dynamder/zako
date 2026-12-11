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

(define (virtual-span-at buffer pos)
  (%virtual-span-at buffer pos))

(define (source-text buffer)
  (%source-text buffer))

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

(provide
  display-pos point-region set-point-region! source-pos source-text
  toggle-point-region! virtual-insert virtual-policy! virtual-remove
  virtual-span-at virtual-text virtual-replace)
