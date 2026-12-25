;;; init.el --- agentic-emacs: a profile that models drive  -*- lexical-binding: t; -*-
;; SPDX-License-Identifier: MIT
;;
;; Plain settings (no backups, no lock files, no local-variable code), then the modules in lisp/. The modules for keys,
;; diagnostics and shell tools load on first use, so a batch start stays short. LSP (eglot) is off unless a language
;; is listed in AEMACS_LSP (see lisp/aemacs-diag.el).

(require 'package)
(setq user-emacs-directory (expand-file-name "var/" aemacs-state-dir))
(make-directory user-emacs-directory t)
(package-initialize)

(setq make-backup-files nil
      auto-save-default nil
      auto-save-list-file-prefix nil
      create-lockfiles nil
      file-precious-flag t
      enable-local-variables nil
      enable-dir-local-variables nil
      enable-local-eval nil
      large-file-warning-threshold nil
      vc-handled-backends nil
      use-short-answers t
      confirm-kill-processes nil
      ring-bell-function #'ignore
      indent-tabs-mode nil
      require-final-newline nil)

(set-language-environment "UTF-8")
(prefer-coding-system 'utf-8-unix)

(add-to-list 'load-path (expand-file-name "lisp" aemacs-src-dir))
(require 'aemacs-api)
;;; init.el ends here
