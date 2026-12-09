;;; I7: C-M-n/p move over syntax nodes and M-x describe-node names the node.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "(a b) c")
(goto-char 0)

(press "C-M-n")
(check-point "forward node" 1 6)
(press "C-M-p")
(check-point "backward node" 1 1)

(delete-region 0 (point-max))
(insert "(define (f x)\n  (+ x 1))\n")
(goto-char 19)
(press "C-M-u")
(check-point "up node" 2 3)

(goto-char 19)
(run-command 'describe-node)
(check "describe-node"
       #t
       (string-prefix? "symbol" (current-message)))
