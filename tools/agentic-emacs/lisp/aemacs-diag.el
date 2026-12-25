;;; aemacs-diag.el --- flymake diagnostics without a language server, eglot opt-in  -*- lexical-binding: t; -*-
;; SPDX-License-Identifier: MIT
;;
;; Adapted from dev-nav.el, dev-shell.el and dev-godot.el of the user's dev modules: the checkers that exist anyway are
;; the diagnostics. shellcheck for shell (sh-mode's own flymake backend), the byte-compiler for Emacs Lisp, the Godot
;; engine (`godot --headless --check-only') for GDScript. The backends run one after the other and the call waits for
;; each report, so a clean file answers at once instead of waiting for a timer.
;;
;; LSP is OFF by default. Set AEMACS_LSP=c,rust (or `aemacs-lsp-languages') to let eglot report for those languages
;; as well; `aemacs-diag-lsp-servers' lists the servers it knows. Eglot is built into Emacs, nothing is installed.

(require 'cl-lib)
(require 'subr-x)
(require 'flymake)
(require 'sh-script)
(require 'aemacs-api)
(require 'gdscript-mode nil t)

(defvar aemacs-diag-timeout 10 "Seconds to wait for one backend.")
(defvar aemacs-lsp-wait 8 "Seconds to wait for a language server to publish diagnostics.")
(defvar aemacs-lsp-languages nil "Languages with eglot switched on; filled from AEMACS_LSP.")

(defconst aemacs-diag-lsp-servers
  '(("c" (c-mode c-ts-mode c++-mode c++-ts-mode) "clangd")
    ("rust" (rust-mode rust-ts-mode) "rust-analyzer")
    ("bash" (sh-mode bash-ts-mode) "bash-language-server" "start")
    ("typescript" (typescript-mode typescript-ts-mode js-mode js-ts-mode) "typescript-language-server" "--stdio"))
  "Opt-in language servers: language, major modes, program and arguments.")

;;; the Godot engine as checker (from dev-godot.el)

(defun aemacs-diag--godot-root ()
  (and buffer-file-name (locate-dominating-file buffer-file-name "project.godot")))

(defun aemacs-diag--godot-parse (output buffer)
  "Diagnostics for BUFFER from the engine's --check-only OUTPUT."
  (let (diags)
    (with-temp-buffer
      (insert output)
      (goto-char (point-min))
      (while (re-search-forward
              (rx "SCRIPT ERROR: " (? "Parse Error: ") (group (+ nonl)) "\n" (* " ") "at: GDScript::reload (res://"
                  (+ (not ":")) ":" (group (+ digit)) ")")
              nil t)
        (let* ((msg (match-string 1)) (line (string-to-number (match-string 2)))
               (region (flymake-diag-region buffer line)))
          (when region
            (push (flymake-make-diagnostic buffer (car region) (cdr region) :error msg) diags)))))
    (nreverse diags)))

(defun aemacs-diag-godot (report-fn &rest _)
  "Flymake backend: the engine's own parser, run on the file as saved on disk."
  (let ((root (aemacs-diag--godot-root)) (exe (executable-find "godot")) (src (current-buffer)))
    (if (not (and root exe (string-suffix-p ".gd" buffer-file-name)))
        (funcall report-fn nil)
      (let ((out (generate-new-buffer " *godot-check*")))
        (make-process
         :name "godot-check" :buffer out :noquery t :connection-type 'pipe
         :command (list exe "--headless" "--path" (expand-file-name root) "--check-only" "--script"
                        (concat "res://" (file-relative-name buffer-file-name root)))
         :sentinel (lambda (p _e)
                     (when (memq (process-status p) '(exit signal))
                       (unwind-protect
                           (when (buffer-live-p src)
                             (funcall report-fn (aemacs-diag--godot-parse (with-current-buffer out (buffer-string)) src)))
                         (kill-buffer out)))))))))

;;; eglot, opt-in

(defun aemacs-diag--lsp-enabled ()
  "The opt-in server entry for the current buffer, or nil."
  (cl-find-if (lambda (e) (and (member (car e) aemacs-lsp-languages) (apply #'derived-mode-p (nth 1 e))
                               (executable-find (nth 2 e))))
              aemacs-diag-lsp-servers))

(defun aemacs-diag--eglot-backend (report-fn &rest _)
  "Connect eglot to the server for this buffer, then let its flymake backend report."
  (require 'eglot)
  (let* ((entry (aemacs-diag--lsp-enabled))
         (eglot-server-programs (cons (cons (nth 1 entry) (cons (nth 2 entry) (nthcdr 3 entry))) eglot-server-programs))
         (eglot-autoshutdown t))
    (unless (eglot-current-server) (let ((current-prefix-arg nil)) (call-interactively #'eglot)))
    (funcall report-fn (aemacs-diag--eglot-wait))))

(defun aemacs-diag--eglot-wait ()
  "Ask eglot for diagnostics until the server has published some, or `aemacs-lsp-wait' seconds pass."
  (let ((deadline (+ (float-time) aemacs-lsp-wait)) got)
    (while (and (null got) (< (float-time) deadline))
      (eglot-flymake-backend (lambda (diags &rest _) (setq got diags)))
      (unless got (accept-process-output nil 0.2)))
    got))

;;; running

(defun aemacs-diag--skipped ()
  "Notes about checks left out for this buffer."
  (when (and (derived-mode-p 'emacs-lisp-mode) (not (trusted-content-p)))
    (list "elisp byte-compile skipped: the file is not trusted (it could run code while compiling); set AEMACS_TRUSTED=DIR to trust a folder")))

(defun aemacs-diag--backends ()
  "Flymake backend functions for the current buffer."
  (let (fns)
    (when (and (derived-mode-p 'sh-mode) (executable-find "shellcheck")) (push #'sh-shellcheck-flymake fns))
    (when (and (derived-mode-p 'emacs-lisp-mode) (trusted-content-p)) (push #'elisp-flymake-byte-compile fns))
    (when (derived-mode-p 'gdscript-mode) (push #'aemacs-diag-godot fns))
    (when (aemacs-diag--lsp-enabled) (push #'aemacs-diag--eglot-backend fns))
    (nreverse fns)))

(defun aemacs-diag--run-backend (fn)
  "Call backend FN and wait for its report; return a list of diagnostics, or a string error."
  (let (result done (deadline (+ (float-time) aemacs-diag-timeout)))
    (condition-case err
        (funcall fn (lambda (diags &rest _) (setq result (and (listp diags) diags) done t)))
      (error (setq result (format "%s: %s" fn (error-message-string err)) done t)))
    (while (and (not done) (< (float-time) deadline)) (accept-process-output nil 0.05))
    (cond ((not done) (format "%s: no report after %d s" fn aemacs-diag-timeout))
          (t result))))

(defun aemacs-diag--type-name (type)
  (pcase type
    (:error "error") (:warning "warning") (:note "note")
    (_ (let ((s (format "%s" type))) (cond ((string-search "error" s) "error") ((string-search "warning" s) "warning") (t "note"))))))

(defun aemacs-diag--position (d)
  "List (LINE COL) of diagnostic D; flymake gives a buffer position or a (LINE . COL) pair."
  (let ((b (flymake-diagnostic-beg d)))
    (if (consp b)
        (list (car b) (1+ (cdr b)))
      (save-excursion (goto-char b) (list (line-number-at-pos) (1+ (current-column)))))))

(defun aemacs-diag--plain (text)
  "TEXT on one line with straight quotes (the profile prints ASCII)."
  (replace-regexp-in-string (rx (any #x2018 #x2019)) "'"
                            (replace-regexp-in-string (rx (+ (any " \n"))) " " text)))

(defun aemacs-diag--row (d)
  (append (aemacs-diag--position d)
          (list (aemacs-diag--type-name (flymake-diagnostic-type d))
                (aemacs-diag--plain (flymake-diagnostic-text d)))))

(defun aemacs-diag-file-text (buf)
  "Diagnostics of BUF as text: count line, then LINE:COL type message."
  (with-current-buffer buf
    (let* ((fns (aemacs-diag--backends)) (rows nil) (errs (aemacs-diag--skipped)))
      (dolist (fn fns)
        (let ((r (aemacs-diag--run-backend fn)))
          (if (stringp r) (push r errs) (dolist (d r) (push (aemacs-diag--row d) rows)))))
      (setq rows (sort rows (lambda (a b) (or (< (car a) (car b)) (and (= (car a) (car b)) (< (cadr a) (cadr b)))))))
      (concat (format "# %s  %d diagnostics (%d error, %d warning), backends: %s\n" (aemacs--rel buffer-file-name) (length rows)
                      (cl-count "error" rows :key (lambda (r) (nth 2 r)) :test #'string=) (cl-count "warning" rows :key (lambda (r) (nth 2 r)) :test #'string=)
                      (cond (fns (mapconcat #'symbol-name fns " ")) (errs "none ran") (t (format "none for %s; LSP is opt-in via AEMACS_LSP" major-mode))))
              (mapconcat (lambda (r) (format "%d:%d %s %s\n" (car r) (nth 1 r) (nth 2 r) (nth 3 r))) rows "")
              (mapconcat (lambda (e) (format "note: %s\n" e)) (nreverse errs) "")))))

(defun aemacs-diag-file (file)
  "Diagnostics of FILE (for use in eval)."
  (aemacs-diag-file-text (aemacs--buffer file)))

(defun aemacs-diag-run (file)
  "Usage: diag FILE - flymake diagnostics: shellcheck, byte-compile, Godot engine; eglot only when AEMACS_LSP names the language."
  (aemacs-diag-file-text (aemacs--buffer file)))

(when-let* ((tr (getenv "AEMACS_TRUSTED")))
  (setq trusted-content (mapcar (lambda (d) (file-name-as-directory (expand-file-name d))) (split-string tr ":" t))))

(when-let* ((env (getenv "AEMACS_LSP")))
  (setq aemacs-lsp-languages (split-string env "," t " ")))

(provide 'aemacs-diag)
;;; aemacs-diag.el ends here
