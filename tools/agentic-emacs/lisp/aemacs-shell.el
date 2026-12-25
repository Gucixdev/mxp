;;; aemacs-shell.el --- shfmt and bats for shell files  -*- lexical-binding: t; -*-
;; SPDX-License-Identifier: MIT
;;
;; Adapted from the user's dev-shell.el: .bats files get bats-mode, shell files are formatted with shfmt (the shfmt
;; package, built on reformatter) and bats runs as `bats --tap' with a timeout instead of a compilation buffer.
;; Shell diagnostics live in aemacs-diag.el (shellcheck through sh-mode's own flymake backend).

(require 'cl-lib)
(require 'subr-x)
(require 'aemacs-api)
(require 'bats-mode)
(require 'shfmt)

(defvar aemacs-shell-bats-timeout 8 "Seconds before bats is stopped.")
(defvar aemacs-shell-bats-max-failures 20 "Failed tests listed in full.")

(defconst aemacs-shell-fmt-modes '(sh-mode bash-ts-mode) "Major modes `fmt' accepts.")

(defun aemacs-shell--shfmt-errors ()
  "Text in the shfmt error buffer, or nil."
  (let ((b (get-buffer "*shfmt errors*")))
    (when (and b (> (buffer-size b) 0)) (string-trim (with-current-buffer b (buffer-string))))))

(defun aemacs-shell--format-buffer ()
  (when-let* ((b (get-buffer "*shfmt errors*"))) (with-current-buffer b (let ((inhibit-read-only t)) (erase-buffer))))
  (shfmt-buffer)
  (when-let* ((err (aemacs-shell--shfmt-errors)))
    (user-error "shfmt failed: %s" err)))

(defun aemacs-shell-fmt (file)
  "Usage: fmt FILE - format a shell file with shfmt; answer is the diff."
  (let* ((buf (aemacs--buffer file))
         (before (with-current-buffer buf (buffer-substring-no-properties (point-min) (point-max)))))
    (unless (executable-find "shfmt") (user-error "shfmt is not on PATH"))
    (unless (apply #'provided-mode-derived-p (buffer-local-value 'major-mode buf) aemacs-shell-fmt-modes)
      (user-error "fmt handles shell files only; %s is in %s" (aemacs--rel (aemacs--abs file))
                  (buffer-local-value 'major-mode buf)))
    (aemacs--commit buf #'aemacs-shell--format-buffer)
    (let ((diff (aemacs--diff-strings before (with-current-buffer buf (buffer-substring-no-properties (point-min) (point-max))))))
      (format "# %s  shfmt %s\n%s" (aemacs--rel (aemacs--abs file)) (if diff "changed the file" "no change") (or diff "")))))

;;; bats

(defun aemacs-shell--tap-summary (out)
  "List (OK NOTOK FAILED-LINES) from the TAP text OUT."
  (let ((ok 0) (bad 0) failed (cur nil))
    (dolist (l (split-string out "\n" t))
      (cond ((string-match-p (rx bos "ok ") l) (cl-incf ok) (setq cur nil))
            ((string-match-p (rx bos "not ok ") l) (cl-incf bad) (setq cur l) (push l failed))
            ((and cur (string-prefix-p "#" l)) (push (concat "    " l) failed))))
    (list ok bad (nreverse failed))))

(defun aemacs-shell--run-bats (file name)
  "Run bats on FILE (test NAME optional); return (CODE . OUTPUT)."
  (with-temp-buffer
    (let ((code (apply #'call-process "timeout" nil t nil
                       (number-to-string aemacs-shell-bats-timeout) bats-program
                       (append (when name (list "-f" (format "^%s$" (regexp-quote name)))) (list "-t" file)))))
      (cons code (buffer-string)))))

(defun aemacs-shell-bats (file &optional name)
  "Usage: bats FILE [TEST-NAME] - run bats --tap; counts first, then the failed tests."
  (unless (executable-find bats-program) (user-error "bats is not on PATH"))
  (let* ((path (aemacs--abs file)))
    (unless (file-exists-p path) (user-error "no such file: %s" (aemacs--rel path)))
    (pcase-let* ((`(,code . ,out) (aemacs-shell--run-bats path (and name (not (string= name "")) name)))
                 (`(,ok ,bad ,failed) (aemacs-shell--tap-summary out)))
      (if (= code 124) (user-error "bats timed out after %d s" aemacs-shell-bats-timeout)
        (format "# %s  bats: %d ok, %d not ok, %d total (exit %d)\n%s" (aemacs--rel path) ok bad (+ ok bad) code
                (if failed (concat (mapconcat #'identity (seq-take failed aemacs-shell-bats-max-failures) "\n") "\n")
                  (if (= (+ ok bad) 0) (concat (string-trim out) "\n") "")))))))

(provide 'aemacs-shell)
;;; aemacs-shell.el ends here
