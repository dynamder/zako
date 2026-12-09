;;; I1: literal isearch state transitions and non-interactive search helpers.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "Alpha beta alpha beta\n")
(goto-char 0)

(check "forward first match" (vector 6 10) (search-forward "beta"))
(check-point "forward leaves point after the match" 1 11)
(check "forward second match" (vector 17 21) (search-forward "beta"))
(check "forward past the end" #f (search-forward "beta"))
(check "backward from the end" (vector 17 21) (search-backward "beta"))
(check-point "backward leaves point before the match" 1 18)
(check "backward second match" (vector 6 10) (search-backward "beta"))
(check "backward past the start" #f (search-backward "beta"))

(goto-char 0)
(check "smart-case matches lower query" (vector 0 5) (search-forward "alpha"))

(goto-char 0)
(check "smart-case keeps upper query exact" (vector 0 5) (search-forward "Alpha"))

(goto-char 0)
(check "smart-case rejects missing uppercase" #f (search-forward "ALPHA"))

(check "lower query folds case" #f (isearch-case-sensitive? "alpha"))
(check "upper query is exact" #t (isearch-case-sensitive? "Alpha"))
(check "cjk has no case" #f (isearch-case-sensitive? "你好"))

;; --- state machine --------------------------------------------------------

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abc abc")
(goto-char 0)

(let* ((s0 (isearch-initial-state 'literal 'forward 0))
       (s1 (isearch-transition s0 "a"))
       (s2 (isearch-transition s1 "b"))
       (s3 (isearch-transition s2 "c"))
       (s4 (isearch-transition s3 "C-s"))
       (s5 (isearch-transition s4 "C-s"))
       (s6 (isearch-transition s5 "C-r"))
       (s7 (isearch-transition s6 "Backspace"))
       (s8 (isearch-transition s7 "x"))
       (s9 (isearch-transition s8 "Backspace"))
       (accepted (isearch-transition s9 "Enter"))
       (cancelled (isearch-transition s3 "C-g"))
       (escaped (isearch-transition s3 "Esc")))
  (check "initial state is active" 'active (isearch-state-status s0))
  (check "typing builds the query" "abc" (isearch-state-query s3))
  (check "first match" (vector 0 3) (isearch-state-match s3))
  (check "repeat moves forward" (vector 4 7) (isearch-state-match s4))
  (check "repeat wraps" (vector 0 3) (isearch-state-match s5))
  (check "wrap is reported" #t (isearch-state-wrapped s5))
  (check "direction switch" 'backward (isearch-state-direction s6))
  (check "backward repeat" (vector 4 7) (isearch-state-match s6))
  (check "backspace edits the query" "ab" (isearch-state-query s7))
  (check "failed search keeps the last match" (vector 4 6) (isearch-state-match s8))
  (check "failure is reported" #t (isearch-state-failing s8))
  (check "backspace recovers" #f (isearch-state-failing s9))
  (check "enter accepts" 'accepted (isearch-state-status accepted))
  (check "c-g cancels" 'cancelled (isearch-state-status cancelled))
  (check "esc cancels" 'cancelled (isearch-state-status escaped)))

;; --- regexp helpers and state ----------------------------------------------

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "alpha 123 beta 456")
(goto-char 0)

(check "regexp forward" (vector 6 9) (search-forward-regexp "[0-9]+"))
(check-point "regexp forward point" 1 10)
(check "regexp backward" (vector 6 9) (search-backward-regexp "[0-9]+"))
(check-point "regexp backward point" 1 7)
(check "invalid regexp surfaces"
       'caught
       (with-handler
         (lambda (error) 'caught)
         (search-forward-regexp "(")))

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "123 abc")
(goto-char 0)

(let* ((s0 (isearch-initial-state 'regexp 'forward 0))
       (s1 (isearch-transition s0 "["))
       (s2 (isearch-transition s1 "0"))
       (s3 (isearch-transition s2 "-"))
       (s4 (isearch-transition s3 "9"))
       (s5 (isearch-transition s4 "]"))
       (s6 (isearch-transition s5 "+")))
  (check "regexp mode is preserved" 'regexp (isearch-state-mode s1))
  (check "invalid regexp is reported" #t (if (isearch-state-error s1) #t #f))
  (check "invalid regexp fails the search" #t (isearch-state-failing s1))
  (check "regexp recovers" #f (isearch-state-error s6))
  (check "regexp match" (vector 0 3) (isearch-state-match s6)))

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "ab\ncd")
(goto-char 0)

(let* ((s0 (isearch-initial-state 'regexp 'forward 0))
       (s1 (isearch-transition s0 "("))
       (s2 (isearch-transition s1 "?"))
       (s3 (isearch-transition s2 "m"))
       (s4 (isearch-transition s3 ")"))
       (s5 (isearch-transition s4 "^"))
       (s6 (isearch-transition s5 "C-s")))
  (check "zero-width match" (vector 0 0) (isearch-state-match s5))
  (check "zero-width repeat advances" (vector 3 3) (isearch-state-match s6)))

(check "C-M-s binding" 'isearch-forward-regexp (lookup-key-exact "C-M-s"))
(check "C-M-r binding" 'isearch-backward-regexp (lookup-key-exact "C-M-r"))
