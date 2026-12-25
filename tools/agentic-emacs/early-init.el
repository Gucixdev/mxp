;;; early-init.el --- agentic-emacs: profile paths before packages start  -*- lexical-binding: t; -*-
;; SPDX-License-Identifier: MIT
;;
;; The code of the profile (this folder) is read-only in use. Everything Emacs writes goes to the STATE folder:
;; $AEMACS_STATE, set by bin/aemacs, default $XDG_DATA_HOME/mxp/agentic-emacs/profile. Nothing is read from or written to
;; ~/.config/emacs or ~/.emacs.d: bin/aemacs also points HOME at the state folder.

(defconst aemacs-src-dir
  (file-name-directory (or load-file-name buffer-file-name))
  "The profile code folder (early-init.el, init.el, lisp/).")

(defconst aemacs-state-dir
  (file-name-as-directory
   (expand-file-name
    (or (getenv "AEMACS_STATE")
        (expand-file-name "mxp/agentic-emacs/profile"
                          (or (getenv "XDG_DATA_HOME") "~/.local/share")))))
  "The writable folder: elpa, var, run, backups, out.")

(setq package-user-dir (expand-file-name "elpa" aemacs-state-dir)
      package-enable-at-startup nil
      custom-file (expand-file-name "var/custom.el" aemacs-state-dir)
      gc-cons-threshold (* 128 1024 1024)
      load-prefer-newer nil
      native-comp-jit-compilation nil
      native-comp-async-report-warnings-errors 'silent
      inhibit-startup-screen t
      site-run-file nil)

(when (fboundp 'startup-redirect-eln-cache)
  (startup-redirect-eln-cache (expand-file-name "var/eln-cache" aemacs-state-dir)))
;;; early-init.el ends here
