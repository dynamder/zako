;;; G1: completion reports no match, and reports an incomplete common prefix
;;; without changing the minibuffer.

(check "no match keeps input"
       "zz"
       (minibuffer-complete "zz" (command-names)))
(check-echo "no match echo" "No match")

(check "incomplete keeps input"
       "lsp-"
       (minibuffer-complete "lsp-" (command-names)))
(check-echo "incomplete echo" "Incomplete")
