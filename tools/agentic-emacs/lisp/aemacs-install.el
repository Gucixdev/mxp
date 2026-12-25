;;; aemacs-install.el --- install the profile packages into the profile's own elpa  -*- lexical-binding: t; -*-
;; SPDX-License-Identifier: MIT
;;
;; Run by install.sh. Packages come from MELPA, GNU ELPA and NonGNU ELPA. After the install it prints one line per
;; package: name, version, and the licence line found in the header of the main file (SPDX line first, else the
;; "General Public License" line).

(require 'package)
(require 'lisp-mnt)

(defconst aemacs-install-packages
  '(evil goto-chg bats-mode shfmt gdscript-mode)
  "Phase 1 list. goto-chg comes with evil; shfmt pulls in reformatter.")

(defun aemacs-install--licence (desc)
  "First licence-looking line in the header of the main file of package DESC."
  (let* ((dir (package-desc-dir desc))
         (name (symbol-name (package-desc-name desc)))
         (file (expand-file-name (concat name ".el") dir)))
    (if (not (file-exists-p file))
        "NO MAIN FILE"
      (with-temp-buffer
        (insert-file-contents file nil 0 6000)
        (goto-char (point-min))
        (cond ((re-search-forward "SPDX-License-Identifier: *\\(.+\\)" nil t) (match-string 1))
              ((re-search-forward "GNU General Public License.*" nil t)
               (let ((l (match-string 0)))
                 (if (re-search-forward "either version [0-9.]+\\|version [0-9.]+" (+ (point) 400) t)
                     (concat l " / " (match-string 0))
                   l)))
              ((re-search-forward "Permission is hereby granted" nil t) "MIT-style text")
              (t "NO LICENCE LINE IN HEADER"))))))

(defun aemacs-install-run ()
  (setq package-archives
        '(("gnu" . "https://elpa.gnu.org/packages/")
          ("nongnu" . "https://elpa.nongnu.org/nongnu/")
          ("melpa" . "https://melpa.org/packages/")))
  (package-initialize)
  (package-refresh-contents)
  (dolist (p aemacs-install-packages)
    (unless (package-installed-p p) (package-install p)))
  (dolist (entry (sort (copy-sequence package-alist) (lambda (a b) (string< (car a) (car b)))))
    (let ((d (cadr entry)))
      (princ (format "%s\t%s\t%s\n" (package-desc-name d)
                     (package-version-join (package-desc-version d))
                     (aemacs-install--licence d))))))

(aemacs-install-run)
;;; aemacs-install.el ends here
