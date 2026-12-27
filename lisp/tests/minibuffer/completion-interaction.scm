;;; Filtering, common prefix, selection cycling, accept, cancel and history.

(test-start "completion-interaction")
(set-buffer (find-buffer "*scratch*"))

(define items (completion-items-from-strings '("alpha" "alpine" "beta" "delta")))

(check "prefix filter" '("alpha" "alpine")
       (map completion-item-label (completion-filter items "al")))
(check "substring fallback" '("alpha")
       (map completion-item-label (completion-filter items "ph")))
(check "no matches" '()
       (completion-filter items "zzz"))
(check "common prefix" "alp"
       (completion-common-prefix (completion-filter items "al")))

(define state (make-completion-state "Pick: " (completion-static-provider items) "" #t))
(check "initial candidates" 4 (length (completion-state-items state)))
(check "initial selection" -1 (completion-state-selected state))

(define down-result (completion-handle-key state "Down"))
(check "down shows list" 'show (completion-result-status down-result))
(check "down selects first" 0
       (completion-state-selected (completion-result-state down-result)))
(check "selection previews label" "alpha"
       (completion-state-input (completion-result-state down-result)))
(check "accept selected value" "alpha"
       (completion-accept-value (completion-result-state down-result)))
(check "accept selected text" "alpha"
       (completion-accept-text (completion-result-state down-result)))

(check "cycle forward wraps" 0
       (completion-state-selected
        (completion-state-cycle
         (completion-state-cycle
          (completion-state-cycle
           (completion-state-cycle (completion-state-cycle state 1) 1) 1) 1) 1)))
(check "cycle backward wraps" 3
       (completion-state-selected (completion-state-cycle state -1)))
(check "C-n cycles forward" 0
       (completion-state-selected
        (completion-result-state (completion-handle-key state "C-n"))))
(check "C-p cycles backward" 3
       (completion-state-selected
        (completion-result-state (completion-handle-key state "C-p"))))

(define extend-state (completion-state-replace-input state "al" -1 "al"))
(define extend-tab (completion-handle-key extend-state "Tab"))
(check "tab extends common prefix" "alp"
       (completion-state-input (completion-result-state extend-tab)))
(check "tab shows list" 'show (completion-result-status extend-tab))

(define typed (completion-state-replace-input state "alp" -1 "alp"))
(define tab-result (completion-handle-key typed "Tab"))
(check "ambiguous tab selects first" 0
       (completion-state-selected (completion-result-state tab-result)))
(check "ambiguous tab previews candidate" "alpha"
       (completion-state-input (completion-result-state tab-result)))
(check "ambiguous tab reports incomplete" "Incomplete"
       (completion-result-message tab-result))

(define ambiguous (make-completion-state
                  "Pick: " (completion-static-provider
                            (completion-items-from-strings '("alpha" "alpine")))
                  "" #t))
(define prefixed (completion-result-state (completion-handle-key ambiguous "Tab")))
(check "first tab fills common prefix" "alp" (completion-state-input prefixed))
(define cycled (completion-handle-key prefixed "Tab"))
(check "ambiguous tab cycles selection" 0
       (completion-state-selected (completion-result-state cycled)))
(check "ambiguous tab reports incomplete" "Incomplete"
       (completion-result-message cycled))
(check "shift tab cycles backward" 1
       (completion-state-selected
        (completion-result-state (completion-handle-key ambiguous "S-Tab"))))

(define unique-state (make-completion-state
                      "Pick: "
                      (completion-static-provider
                       (completion-items-from-strings '("undo" "redo")))
                      "un" #t))
(define unique-tab (completion-result-state
                    (completion-handle-key unique-state "Tab")))
(check "unique tab completes input" "undo"
       (completion-state-input unique-tab))
(check "typed accept" "draft"
       (completion-accept-value
        (completion-state-replace-input unique-state "draft" -1 "draft")))

(check "C-g cancels" 'cancel
       (completion-result-status (completion-handle-key state "C-g")))
(check "Esc cancels" 'cancel
       (completion-result-status (completion-handle-key state "Esc")))
(check "Enter accepts" 'accept
       (completion-result-status (completion-handle-key state "Enter")))

(minibuffer-clear-history! "History: ")
(minibuffer-record-history! "History: " "one")
(minibuffer-record-history! "History: " "two")
(minibuffer-record-history! "History: " "two")
(check "history keeps newest once" '("two" "one")
       (minibuffer-history "History: "))

(define history-state (make-completion-state
                       "History: " (completion-static-provider '()) "draft" #f))
(define older-1 (completion-result-state
                 (completion-handle-key history-state "M-p")))
(check "M-p older" "two" (completion-state-input older-1))
(define older-2 (completion-result-state
                 (completion-handle-key older-1 "M-p")))
(check "M-p oldest" "one" (completion-state-input older-2))
(check "M-p clamps at oldest" "one"
       (completion-state-input
        (completion-result-state (completion-handle-key older-2 "M-p"))))
(check "M-n newer" "two"
       (completion-state-input
        (completion-result-state (completion-handle-key older-2 "M-n"))))
(check "M-n restores draft" "draft"
       (completion-state-input
        (completion-result-state
         (completion-handle-key
          (completion-result-state (completion-handle-key older-2 "M-n"))
          "M-n"))))
(check "Up navigates history without candidates" "two"
       (completion-state-input
        (completion-result-state (completion-handle-key history-state "Up"))))
(check "Down navigates history without candidates" "draft"
       (completion-state-input
        (completion-result-state
         (completion-handle-key
          (completion-result-state (completion-handle-key history-state "Up"))
          "Down"))))
(minibuffer-clear-history! "History: ")
