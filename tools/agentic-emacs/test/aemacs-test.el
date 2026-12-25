;;; aemacs-test.el --- ert tests for the agentic-emacs profile  -*- lexical-binding: t; -*-
;; SPDX-License-Identifier: MIT
;;
;; Run by test.sh in a batch Emacs with the profile loaded. Scratch files go to $AEMACS_STATE/scratch/ert/.

(require 'ert)
(require 'aemacs-api)
(require 'aemacs-keys)
(require 'aemacs-diag)

(defvar aemacs-test-dir
  (let ((d (expand-file-name "scratch/ert/" aemacs-state-dir))) (make-directory d t) d))

(defun aemacs-test-file (name text)
  "Write TEXT to NAME in the scratch folder and return the path."
  (let ((p (expand-file-name name aemacs-test-dir)) (coding-system-for-write 'utf-8-unix))
    (write-region text nil p nil 'silent)
    p))

(ert-deftest aemacs-keys-parse-allows-edit-keys ()
  (should (= (length (aemacs-keys--parse "w ciw XX <esc> j 0 dd")) 11)))

(ert-deftest aemacs-keys-parse-refuses-meta-and-function-keys ()
  (dolist (k '("M-x" "C-x" "<f10>" "C-c"))
    (should-error (aemacs-keys--parse k) :type 'user-error)))

(ert-deftest aemacs-keys-parse-refuses-long-strings ()
  (should-error (aemacs-keys--parse (make-string (1+ aemacs-keys-max-bytes) ?x)) :type 'user-error))

(ert-deftest aemacs-keys-denied-list-has-quit ()
  (should (memq 'evil-save-modified-and-close aemacs-keys-denied-commands))
  (should (memq 'kill-emacs aemacs-keys-blocked-functions)))

(ert-deftest aemacs-diff-shows-change ()
  (let ((d (aemacs--diff-strings "a\nb\n" "a\nc\n")))
    (should (string-search "-b" d))
    (should (string-search "+c" d))))

(ert-deftest aemacs-eval-refuses-file-delete ()
  (should-error (aemacs--eval-check '(delete-file "x")))
  (should-error (aemacs--eval-check '(let ((f #'delete-file)) (funcall f "x")))))

(ert-deftest aemacs-eval-accepts-pure-forms ()
  (aemacs--eval-check '(let ((x 2)) (format "%d" (+ x 3))))
  (should t))

(ert-deftest aemacs-balance-detects-open-paren ()
  (with-temp-buffer
    (emacs-lisp-mode)
    (insert "(a (b)\n")
    (should (aemacs--balance-error-line)))
  (with-temp-buffer
    (emacs-lisp-mode)
    (insert "(a (b))\n")
    (should-not (aemacs--balance-error-line))))

(ert-deftest aemacs-refuses-binary-file ()
  (let ((p (aemacs-test-file "bin.dat" (concat "abc" (string 0) "def"))))
    (should-error (aemacs--refuse-path p nil))))

(ert-deftest aemacs-refuses-missing-file ()
  (should-error (aemacs--refuse-path (expand-file-name "no-such-file.txt" aemacs-test-dir) nil)))

(ert-deftest aemacs-refuses-directory ()
  (should-error (aemacs--refuse-path aemacs-test-dir nil)))

(ert-deftest aemacs-disk-unsaved-refused ()
  (let* ((p (aemacs-test-file "changed.txt" "one\ntwo\n")) (buf (aemacs--buffer p)))
    (with-current-buffer buf (goto-char (point-max)) (insert "unsaved\n"))
    (sleep-for 1.1)
    (aemacs-test-file "changed.txt" "on disk now\n")
    (should-error (aemacs--buffer p))
    (with-current-buffer buf (set-buffer-modified-p nil))
    (kill-buffer buf)))

(ert-deftest aemacs-disk-clean-reread ()
  (let* ((p (aemacs-test-file "changed2.txt" "old\n")) (buf (aemacs--buffer p)))
    (sleep-for 1.1)
    (aemacs-test-file "changed2.txt" "new\n")
    (with-current-buffer (aemacs--buffer p)
      (should (string= (buffer-string) "new\n")))
    (kill-buffer buf)))

(ert-deftest aemacs-outline-markdown-uses-fallback ()
  (let ((p (aemacs-test-file "o.md" "# Title\n\ntext\n\n## Part\n")))
    (should (string-match-p "Part" (aemacs-outline p)))))

(ert-deftest aemacs-diag-shell-finds-quoting ()
  (let ((p (aemacs-test-file "d.sh" "#!/bin/sh\nf=$1\necho $f\n")))
    (should (string-match-p "SC2086" (aemacs-diag-run p)))))

(ert-deftest aemacs-diag-unknown-mode-says-so ()
  (let ((p (aemacs-test-file "d.txt" "hello\n")))
    (should (string-match-p "none for" (aemacs-diag-run p)))))

(ert-deftest aemacs-lsp-is-off-by-default ()
  (should-not aemacs-lsp-languages))

(provide 'aemacs-test)
;;; aemacs-test.el ends here
