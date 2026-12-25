;;; aemacs-keys.el --- run an evil key string on one file  -*- lexical-binding: t; -*-
;; SPDX-License-Identifier: MIT
;;
;; A key string such as "w ciw XX <esc> j 0 dd" is split into tokens, checked against an allow list, and run with evil
;; in normal state on one buffer, starting at line 1. The answer is a unified diff. Guards while the keys run: only
;; tokens from the allow list (no M-x, C-x, function keys); ex commands only from `aemacs-keys-ex-allowed' (no shell,
;; no write, no edit, no normal); no process or file write; at most `aemacs-keys-budget' commands (stops 100000@q);
;; the buffer is put back on any error or when --dry is given.

(require 'cl-lib)
(require 'subr-x)
(require 'aemacs-api)
(setq evil-want-integration t evil-want-keybinding nil evil-undo-system 'undo-redo
      evil-want-C-u-scroll nil evil-search-module 'evil-search)
(require 'evil)

(defvar aemacs-keys-max-bytes 2000 "Longest key string accepted.")
(defvar aemacs-keys-budget 20000 "Most commands one key string may run.")
(defvar aemacs-keys--active nil "Non-nil while keys run: the guards are on.")
(defvar aemacs-keys--count 0)

(defconst aemacs-keys-specials
  '(("<esc>" . "<escape>") ("<escape>" . "<escape>") ("ESC" . "<escape>") ("RET" . "RET") ("<return>" . "RET")
    ("TAB" . "TAB") ("<tab>" . "TAB") ("SPC" . "SPC") ("DEL" . "DEL") ("<backspace>" . "DEL")
    ("<left>" . "<left>") ("<right>" . "<right>") ("<up>" . "<up>") ("<down>" . "<down>")
    ("<home>" . "<home>") ("<end>" . "<end>"))
  "Token -> kbd text for the named keys a key string may use.")

(defconst aemacs-keys-chords "rodubfeyvhnp" "Letters allowed after C- (C-r is redo).")

(defconst aemacs-keys-ex-allowed
  '(evil-change evil-copy evil-move evil-ex-delete evil-ex-yank evil-ex-put evil-ex-join evil-align-left
    evil-align-right evil-align-center evil-ex-global evil-ex-global-inverted evil-ex-substitute
    evil-ex-repeat-substitute evil-ex-repeat-substitute-with-flags evil-ex-repeat-substitute-with-search
    evil-ex-repeat-substitute-with-search-and-flags evil-ex-nohighlight evil-shift-left evil-shift-right
    evil-ex-line-number evil-set-col-0-mark evil-ex-sort)
  "Ex command functions a key string may run.")

(defconst aemacs-keys-denied-commands
  '(execute-extended-command eval-expression eval-last-sexp eval-buffer eval-region shell-command
    shell-command-on-region async-shell-command shell eshell term ansi-term compile recompile find-file
    find-file-other-window find-alternate-file find-file-at-point dired kill-emacs save-buffers-kill-emacs
    save-buffers-kill-terminal suspend-frame switch-to-buffer kill-buffer write-file save-some-buffers
    save-buffer load-file load-library evil-shell-command evil-quit evil-quit-all evil-save-and-close
    evil-save-and-quit evil-edit evil-write evil-lookup evil-goto-definition evil-find-file-at-point-with-line
    evil-jump-to-tag xref-find-definitions browse-url evil-execute-in-emacs-state evil-emacs-state
    evil-save-modified-and-close evil-delete-buffer evil-window-delete evil-window-new evil-window-split
    evil-window-vsplit evil-buffer-new evil-buffer evil-prev-buffer evil-next-buffer)
  "Commands refused by the pre-command guard.")

;;; parsing

(defun aemacs-keys--token (tok)
  "Key events (a vector) for the token TOK, or a user error."
  (let ((special (cdr (assoc tok aemacs-keys-specials))))
    (cond (special (kbd special))
          ((string-match (rx bos "C-" (group (any "a-z")) eos) tok)
           (if (string-search (match-string 1 tok) aemacs-keys-chords)
               (kbd tok)
             (user-error "key %s is not allowed (allowed chords: C-[%s])" tok aemacs-keys-chords)))
          ((string-match-p (rx bos (or (seq (any "CMSsHA") "-" nonl) (seq "<" (+ nonl) ">")) eos) tok)
           (user-error "key %s is not allowed; named keys: %s" tok
                       (mapconcat #'car aemacs-keys-specials " ")))
          (t (vconcat tok)))))

(defun aemacs-keys--parse (keys)
  "One vector of key events for the key string KEYS."
  (when (> (string-bytes keys) aemacs-keys-max-bytes)
    (user-error "key string is %d bytes, over the %d byte limit" (string-bytes keys) aemacs-keys-max-bytes))
  (let ((toks (split-string keys (rx (+ (any " \t\n"))) t)))
    (unless toks (user-error "empty key string"))
    (apply #'vconcat (mapcar #'aemacs-keys--token toks))))

;;; guards

(defun aemacs-keys--pre-command ()
  (when aemacs-keys--active
    (when (> (cl-incf aemacs-keys--count) aemacs-keys-budget)
      (user-error "command budget of %d exceeded; stopped" aemacs-keys-budget))
    (when (memq this-command aemacs-keys-denied-commands)
      (user-error "command %s is not allowed in a key string" this-command))))

(defun aemacs-keys--ex-guard (_range command &optional argument)
  "Before an ex command runs: only allowed commands, no expression replacement."
  (when aemacs-keys--active
    (let ((fn (and command (not (string= command "")) (evil-ex-completed-binding command))))
      (when (and fn (not (memq fn aemacs-keys-ex-allowed)))
        (user-error "ex command %s (%s) is not allowed in a key string" command fn))
      (when (and (stringp argument) (string-match-p (rx (or "\\=" "\\,")) argument))
        (user-error "replacement expressions are not allowed in a key string")))))

(defun aemacs-keys--block (fn &rest _)
  (when aemacs-keys--active
    (user-error "%s is blocked while a key string runs" fn)))

(defconst aemacs-keys-blocked-functions
  '(make-process call-process call-process-region process-file start-process start-file-process
    shell-command-to-string write-region delete-file rename-file copy-file make-directory find-file-noselect
    kill-emacs save-buffers-kill-emacs)
  "Functions that fail while a key string runs.")

(defun aemacs-keys--install-guards ()
  (add-hook 'pre-command-hook #'aemacs-keys--pre-command)
  (advice-add 'evil-ex-call-command :before #'aemacs-keys--ex-guard)
  (dolist (f aemacs-keys-blocked-functions)
    (advice-add f :before (apply-partially #'aemacs-keys--block f) '((name . aemacs-keys-block)))))

(unless (advice-member-p #'aemacs-keys--ex-guard 'evil-ex-call-command)
  (aemacs-keys--install-guards))

;;; running

(defun aemacs-keys--run-events (buf events)
  "Run EVENTS with evil in normal state in BUF, from line 1. Returns the final evil state."
  (save-window-excursion
    (switch-to-buffer buf)
    (with-current-buffer buf
      (unless evil-mode (evil-mode 1))
      (evil-local-mode 1)
      (goto-char (point-min))
      (evil-normal-state)
      (let ((aemacs-keys--active t) (aemacs-keys--count 0) (inhibit-message t))
        (execute-kbd-macro events))
      (unless (eq (window-buffer (selected-window)) buf)
        (user-error "the keys changed the current buffer; refused"))
      (prog1 evil-state (when (memq evil-state '(insert replace visual operator)) (evil-normal-state))))))

(defun aemacs-keys--restore (buf text modified)
  (with-current-buffer buf
    (let ((inhibit-read-only t))
      (erase-buffer) (insert text))
    (set-buffer-modified-p modified)))

(defun aemacs-keys--check-balance (buf was-balanced)
  "Refuse a result that unbalances a Lisp buffer that was balanced before."
  (with-current-buffer buf
    (when (and was-balanced (derived-mode-p 'lisp-data-mode))
      (let ((bad (aemacs--balance-error-line)))
        (when bad (user-error "edit refused: unbalanced brackets near line %d; file unchanged" bad))))))

(defun aemacs-keys--apply (buf events)
  "Run EVENTS on BUF; return (BEFORE AFTER STATE LINE). The buffer keeps the result."
  (let* ((before (with-current-buffer buf (buffer-substring-no-properties (point-min) (point-max))))
         (was (buffer-modified-p buf))
         (balanced (with-current-buffer buf (null (aemacs--balance-error-line)))))
    (condition-case err
        (let ((state (aemacs-keys--run-events buf events)))
          (aemacs-keys--check-balance buf balanced)
          (with-current-buffer buf
            (list before (buffer-substring-no-properties (point-min) (point-max)) state (line-number-at-pos))))
      (error (aemacs-keys--restore buf before was) (aemacs-keys--resignal err)))))

(defun aemacs-keys--resignal (err)
  "Signal ERR again; a pending operator at the end of the keys gets a plain message."
  (if (and (eq (car err) 'wrong-type-argument) (eq (cadr err) 'commandp))
      (user-error "the key string ended inside an unfinished command (an operator waits for a motion)")
    (signal (car err) (cdr err))))

(defun aemacs-keys-run (file keys &optional flag)
  "Usage: keys FILE \"KEYS\" [--dry] - run an evil key string on FILE from line 1; answer is the diff."
  (let* ((events (aemacs-keys--parse keys))
         (buf (aemacs--buffer file))
         (was (buffer-modified-p buf))
         (dry (equal flag "--dry"))
         (res (aemacs-keys--apply buf events))
         (diff (aemacs--diff-strings (nth 0 res) (nth 1 res))))
    (cond (dry (aemacs-keys--restore buf (nth 0 res) was))
          (diff (aemacs--save buf)))
    (format "# %s  keys ran, %s, end state %s at line %d, now %d lines\n%s"
            (aemacs--rel (aemacs--abs file))
            (cond (dry "dry run, file unchanged") (diff "saved") (t "no change"))
            (nth 2 res) (nth 3 res)
            (with-temp-buffer (insert (nth 1 res)) (count-lines (point-min) (point-max)))
            (or diff ""))))

(provide 'aemacs-keys)
;;; aemacs-keys.el ends here
