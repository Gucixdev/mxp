;;; aemacs-api.el --- buffer-based file API behind bin/aemacs  -*- lexical-binding: t; -*-
;; SPDX-License-Identifier: MIT
;;
;; Adapted from claude-api.el in the user's own dev modules (read with line numbers, outline, grep, replace, write,
;; insert, delete, save, diff, limited eval), reworked for a separate profile: requests arrive as a file of NUL separated
;; fields (caller directory, command, arguments) and the answer goes to a file. Commands are functions of strings listed
;; in `aemacs-commands'; a daemon keeps buffers between calls, a batch run does not. Errors come back as "ERROR: ...".

(require 'cl-lib)
(require 'subr-x)
(require 'imenu)

(defvar aemacs-cwd nil "Directory of the caller; relative paths and output are relative to it.")
(defvar aemacs-read-lines 2000 "Default number of lines `aemacs-read' returns.")
(defvar aemacs-max-line-chars 2000 "Longer lines are cut in `aemacs-read' output.")
(defvar aemacs-grep-limit 200 "Default cap on lines `aemacs-grep' returns.")
(defvar aemacs-max-file-bytes (* 16 1024 1024) "Larger files are not opened; use grep.")
(defvar aemacs-commands nil "Alist NAME -> (FUNCTION . FEATURE-TO-REQUIRE-FIRST).")

;;; plumbing

(defun aemacs-register (name fn &optional feature)
  "Make command NAME call FN; FEATURE is required before the call."
  (setf (alist-get name aemacs-commands nil nil #'string=) (cons fn feature)))

(defun aemacs--read-request (file)
  "List of NUL separated fields of FILE."
  (with-temp-buffer
    (let ((coding-system-for-read 'utf-8-unix)) (insert-file-contents file))
    (let ((s (buffer-string)))
      (butlast (split-string s (string 0))))))

(defun aemacs--check-arity (fn name args)
  (let* ((ar (func-arity fn)) (n (length args)))
    (when (or (< n (car ar)) (and (numberp (cdr ar)) (> n (cdr ar))))
      (user-error "%s: wrong number of arguments (%d). %s" name n
                  (car (split-string (or (documentation fn) "") "\n"))))))

(defun aemacs--dispatch (fields)
  (let* ((name (car fields)) (entry (cdr (assoc name aemacs-commands))))
    (unless entry
      (user-error "unknown command %s; known: %s" name (mapconcat #'car aemacs-commands " ")))
    (when (cdr entry) (require (cdr entry)))
    (aemacs--check-arity (car entry) name (cdr fields))
    (apply (car entry) (cdr fields))))

(defun aemacs--error-text (err)
  "ERROR line for ERR, cut to 400 characters."
  (let ((m (error-message-string err)))
    (format "ERROR: %s" (if (> (length m) 400) (concat (substring m 0 400) "...") m))))

(defun aemacs-run (reqfile outfile)
  "Run the request in REQFILE and write the answer text to OUTFILE. Always returns t."
  (let* ((fields (aemacs--read-request reqfile))
         (aemacs-cwd (file-name-as-directory (car fields)))
         (default-directory aemacs-cwd)
         (res (condition-case err
                  (let ((v (aemacs--dispatch (cdr fields))))
                    (if (stringp v) v (prin1-to-string v)))
                ((error quit) (aemacs--error-text err)))))
    (let ((coding-system-for-write 'utf-8-unix))
      (with-temp-file outfile (insert (aemacs--finish res aemacs-cwd))))
    t))

(defun aemacs--finish (res cwd)
  "RES without the caller directory prefix, ending in a newline."
  (let ((r (replace-regexp-in-string (regexp-quote cwd) "" res t t)))
    (if (or (string= r "") (string-suffix-p "\n" r)) r (concat r "\n"))))

(defun aemacs--int (s &optional what)
  "S as a natural number, nil when S is nil or empty."
  (cond ((or (null s) (string= s "")) nil)
        ((string-match-p "\\`[0-9]+\\'" s) (string-to-number s))
        (t (user-error "%s must be a number, got %s" (or what "argument") s))))

(defun aemacs--abs (file) (expand-file-name file (or aemacs-cwd default-directory)))

(defun aemacs--rel (path)
  "PATH relative to the caller directory when it lies under it, else PATH."
  (let ((cwd (file-name-as-directory (expand-file-name (or aemacs-cwd default-directory)))))
    (if (string-prefix-p cwd (expand-file-name path))
        (file-relative-name path cwd)
      path)))

(defun aemacs--slurp (file)
  (with-temp-buffer
    (let ((coding-system-for-read 'utf-8-unix)) (insert-file-contents file))
    (buffer-string)))

(defun aemacs--trim-nl (s) (if (string-suffix-p "\n" s) (substring s 0 -1) s))

;;; buffers

(defun aemacs--looks-binary-p (path)
  (with-temp-buffer
    (set-buffer-multibyte nil)
    (insert-file-contents-literally path nil 0 8192)
    (goto-char (point-min))
    (search-forward (string 0) nil t)))

(defun aemacs--refuse-path (path create)
  "Signal a user error when PATH cannot be opened as text."
  (cond ((file-directory-p path) (user-error "%s is a directory" (aemacs--rel path)))
        ((and (not create) (not (file-exists-p path)) (not (get-file-buffer path)))
         (user-error "no such file: %s" (aemacs--rel path)))
        ((and (file-exists-p path) (> (file-attribute-size (file-attributes path)) aemacs-max-file-bytes))
         (user-error "%s is %d bytes, over the %d byte limit; use grep" (aemacs--rel path)
                     (file-attribute-size (file-attributes path)) aemacs-max-file-bytes))
        ((and (file-exists-p path) (aemacs--looks-binary-p path))
         (user-error "%s looks like a binary file" (aemacs--rel path)))))

(defun aemacs--sync-with-disk (buf path)
  "Take the disk content into BUF unless BUF holds unsaved edits."
  (with-current-buffer buf
    (when (and buffer-file-name (file-exists-p buffer-file-name) (not (verify-visited-file-modtime buf)))
      (if (buffer-modified-p)
          (user-error "%s changed on disk and the buffer has unsaved changes; revert or save first" (aemacs--rel path))
        (revert-buffer t t t)))))

(defun aemacs--buffer (file &optional create)
  "The buffer visiting FILE, in step with the disk. With CREATE a missing file gets an empty buffer."
  (let ((path (aemacs--abs file)))
    (aemacs--refuse-path path create)
    (let ((buf (find-file-noselect path t)))
      (aemacs--sync-with-disk buf path)
      buf)))

(defun aemacs--backup (path)
  "Copy PATH into the backups folder of the profile before it is overwritten."
  (when (and (file-exists-p path) (boundp 'aemacs-state-dir))
    (let ((dir (expand-file-name "backups" aemacs-state-dir)))
      (make-directory dir t)
      (copy-file path (expand-file-name (format "%s-%s" (format-time-string "%Y%m%d-%H%M%S")
                                                (file-name-nondirectory path))
                                        dir)
                 t))))

(defun aemacs--save (buf)
  (with-current-buffer buf
    (when (buffer-modified-p)
      (make-directory (file-name-directory buffer-file-name) t)
      (aemacs--backup buffer-file-name)
      (save-buffer))))

(defun aemacs--line-at (pos) (save-excursion (goto-char pos) (line-number-at-pos nil t)))

(defun aemacs--balance-error-line ()
  "Line of the first unbalanced bracket in a Lisp buffer, or nil when balanced."
  (save-excursion
    (condition-case nil
        (progn (check-parens) nil)
      (error (line-number-at-pos)))))

(defun aemacs--commit (buf thunk)
  "Run THUNK on BUF in one change group, refuse an edit that unbalances a Lisp buffer, then save."
  (with-current-buffer buf
    (let ((lisp (derived-mode-p 'lisp-data-mode))
          (was-modified (buffer-modified-p))
          (balanced-before nil))
      (when lisp (setq balanced-before (null (aemacs--balance-error-line))))
      (condition-case err
          (atomic-change-group
            (save-excursion (save-restriction (widen) (funcall thunk)))
            (when (and lisp balanced-before)
              (let ((bad (aemacs--balance-error-line)))
                (when bad (user-error "edit refused: unbalanced brackets near line %d; file unchanged" bad)))))
        (error (set-buffer-modified-p was-modified) (signal (car err) (cdr err))))
      (aemacs--save buf))))

;;; reading

(defun aemacs--numbered-lines (from to)
  (let (out)
    (goto-char (point-min))
    (forward-line (1- from))
    (cl-loop for n from from to to
             do (let ((l (buffer-substring-no-properties (line-beginning-position) (line-end-position))))
                  (push (format "%6d\t%s" n
                                (if (> (length l) aemacs-max-line-chars)
                                    (format "%s ...[line cut, %d chars]" (substring l 0 aemacs-max-line-chars) (length l))
                                  l))
                        out))
             (forward-line 1))
    (nreverse out)))

(defun aemacs-read (file &optional from to)
  "Usage: read FILE [FROM [TO]] - lines FROM..TO (1-based) with numbers, from the buffer."
  (with-current-buffer (aemacs--buffer file)
    (save-restriction
      (widen)
      (let* ((total (count-lines (point-min) (point-max)))
             (from (max 1 (or (aemacs--int from "FROM") 1)))
             (to (min total (or (aemacs--int to "TO") (+ from aemacs-read-lines -1)))))
        (when (and (> total 0) (> from total))
          (user-error "FROM %d is past the end; %s has %d lines" from (aemacs--rel buffer-file-name) total))
        (when (< to from) (setq to (1- from)))
        (concat (format "# %s  lines %d-%d of %d  mode=%s%s\n" (aemacs--rel buffer-file-name) from (max from to)
                        total major-mode (if (buffer-modified-p) "  [UNSAVED CHANGES IN BUFFER]" ""))
                (if (= total 0) "(empty file)\n"
                  (concat (mapconcat #'identity (aemacs--numbered-lines from to) "\n") "\n")))))))

;;; outline

(defconst aemacs-outline-fallbacks
  `(("md" . ,(rx bol (** 1 6 "#") " " (+ nonl)))
    ("rs" . ,(rx bol (* blank) (? "pub" (? "(" (* (not ")")) ")") " ") (? "async ")
                 (or "fn" "struct" "enum" "trait" "impl" "mod") (+ blank) (+ nonl)))
    ("py" . ,(rx bol (* blank) (or "def" "class") (+ blank) (+ nonl)))
    ("go" . ,(rx bol "func" (+ blank) (+ nonl)))
    ("ts" . ,(rx bol (* blank) (? "export ") (or "function" "class" "interface") (+ blank) (+ nonl)))
    ("bats" . ,(rx bol "@test" (+ blank) (+ nonl))))
  "File extension -> regexp of definition lines, used when imenu gives nothing.")

(defun aemacs--imenu-rows ()
  (let (rows)
    (cl-labels ((walk (alist prefix)
                  (dolist (e alist)
                    (cond ((and (consp e) (listp (cdr e)) (consp (cadr e)) (not (markerp (cdr e))))
                           (walk (cdr e) (concat prefix (car e) "/")))
                          ((and (consp e) (or (markerp (cdr e)) (integerp (cdr e)))
                                (not (string-prefix-p "*Rescan*" (car e))))
                           (push (cons (aemacs--line-at (cdr e)) (concat prefix (car e))) rows))))))
      (walk (condition-case nil (imenu--make-index-alist t) (error nil)) ""))
    rows))

(defun aemacs--regexp-rows (re)
  (let (rows)
    (save-excursion
      (goto-char (point-min))
      (while (re-search-forward re nil t)
        (push (cons (aemacs--line-at (match-beginning 0)) (string-trim (match-string 0))) rows)
        (goto-char (1+ (match-end 0)))))
    rows))

(defun aemacs-outline (file)
  "Usage: outline FILE - definitions or headings with line numbers (imenu, else a regexp by extension)."
  (with-current-buffer (aemacs--buffer file)
    (save-restriction
      (widen)
      (let* ((ext (or (file-name-extension buffer-file-name) ""))
             (re (cdr (assoc ext aemacs-outline-fallbacks)))
             (rows (or (aemacs--imenu-rows) (and re (aemacs--regexp-rows re))))
             (rows (sort rows (lambda (a b) (< (car a) (car b))))))
        (concat (format "# %s  %d lines  mode=%s  %d entries\n" (aemacs--rel buffer-file-name)
                        (count-lines (point-min) (point-max)) major-mode (length rows))
                (if rows
                    (concat (mapconcat (lambda (r) (format "%6d  %s" (car r) (cdr r))) rows "\n") "\n")
                  "(no outline for this file type)\n"))))))

;;; search

(defun aemacs--grep-buffer (buf regexp limit)
  "Matching lines of BUF (with unsaved edits) as file:line:text rows."
  (with-current-buffer buf
    (save-excursion
      (save-restriction
        (widen)
        (goto-char (point-min))
        (let (rows (n 0) (case-fold-search nil))
          (while (and (re-search-forward regexp nil t) (< n limit))
            (cl-incf n)
            (push (format "%s:%d:%s" (aemacs--rel buffer-file-name) (line-number-at-pos nil t)
                          (buffer-substring-no-properties (line-beginning-position) (line-end-position)))
                  rows)
            (end-of-line))
          (nreverse rows))))))

(defun aemacs--grep-options (opts)
  "Parse OPTS (strings: PATH, -g GLOB, -n LIMIT, -C N, -i) into a plist."
  (let (path glob limit ctx icase)
    (while opts
      (let ((o (pop opts)))
        (cond ((string= o "-g") (setq glob (or (pop opts) (user-error "-g needs a glob"))))
              ((string= o "-n") (setq limit (aemacs--int (pop opts) "-n")))
              ((string= o "-C") (setq ctx (aemacs--int (pop opts) "-C")))
              ((string= o "-i") (setq icase t))
              (t (setq path o)))))
    (list :path path :glob glob :limit limit :ctx ctx :icase icase)))

(defun aemacs--rg (regexp path opts)
  "Run ripgrep; return (CODE . OUTPUT)."
  (let ((args (append (list "--no-config" "--no-heading" "--with-filename" "--line-number" "--color" "never"
                            "--max-columns" "300" "--max-columns-preview" "--max-filesize" "8M"
                            "--max-count" "200")
                      (when (plist-get opts :icase) '("-i"))
                      (when (> (or (plist-get opts :ctx) 0) 0) (list "-C" (number-to-string (plist-get opts :ctx))))
                      (when (plist-get opts :glob) (list "-g" (plist-get opts :glob)))
                      (list "-e" regexp "--" path))))
    (with-temp-buffer
      (let ((code (apply #'call-process "rg" nil t nil args)))
        (cons code (buffer-string))))))

(defun aemacs-grep (regexp &rest options)
  "Usage: grep REGEX [PATH] [-g GLOB] [-n LIMIT] [-C CTX] [-i] - count first, then file:line:text rows."
  (let* ((opts (aemacs--grep-options options))
         (path (aemacs--abs (or (plist-get opts :path) ".")))
         (limit (or (plist-get opts :limit) aemacs-grep-limit))
         (visiting (and (file-regular-p path) (get-file-buffer path))))
    (if (and visiting (buffer-modified-p visiting))
        (aemacs--grep-format regexp (aemacs--grep-buffer visiting regexp limit) limit)
      (let* ((res (aemacs--rg regexp (aemacs--rel path) opts)))
        (cond ((= (car res) 1) (format "# 0 lines for %s\n(no matches)\n" regexp))
              ((> (car res) 1) (format "ERROR: rg exited %d: %s" (car res) (string-trim (cdr res))))
              (t (aemacs--grep-format regexp (split-string (cdr res) "\n" t) limit)))))))

(defun aemacs--grep-format (regexp lines limit)
  (let ((n (length lines)))
    (if (null lines)
        (format "# 0 lines for %s\n(no matches)\n" regexp)
      (concat (format "# %d lines for %s%s\n" n regexp
                      (if (> n limit) (format ", showing the first %d; narrow with PATH, -g or a longer regex" limit) ""))
              (mapconcat #'identity (seq-take lines limit) "\n") "\n"))))

;;; editing

(defun aemacs--positions (old)
  (let (positions (case-fold-search nil))
    (goto-char (point-min))
    (while (search-forward old nil t) (push (match-beginning 0) positions))
    (nreverse positions)))

(defun aemacs--replace-in (old new all)
  "Replace OLD by NEW in the current buffer; return the first line changed."
  (let ((positions (aemacs--positions old)))
    (cond ((null positions) (user-error "old text not found"))
          ((and (cdr positions) (not all))
           (user-error "old text is not unique: %d occurrences (lines %s); add context or pass --all"
                       (length positions)
                       (mapconcat (lambda (p) (number-to-string (aemacs--line-at p))) (seq-take positions 8) ","))))
    (let ((first (aemacs--line-at (car positions))))
      (dolist (p (reverse positions))
        (goto-char p) (delete-region p (+ p (length old))) (insert new))
      (cons (length positions) first))))

(defun aemacs-replace (file oldfile newfile &optional flag)
  "Usage: replace FILE OLDFILE NEWFILE [--all] - OLDFILE and NEWFILE hold the texts (bin/aemacs fills them from stdin)."
  (let ((old (aemacs--trim-nl (aemacs--slurp oldfile)))
        (new (aemacs--trim-nl (aemacs--slurp newfile)))
        (buf (aemacs--buffer file)) res)
    (when (string= old "") (user-error "old text is empty"))
    (aemacs--commit buf (lambda () (setq res (aemacs--replace-in old new (equal flag "--all")))))
    (format "replaced %d occurrence(s) in %s (first at line %d)" (car res) (aemacs--rel (aemacs--abs file)) (cdr res))))

(defun aemacs-write (file contentfile)
  "Usage: write FILE CONTENTFILE - FILE gets exactly the text of CONTENTFILE (stdin through bin/aemacs)."
  (let* ((path (aemacs--abs file)) (new (not (file-exists-p path)))
         (buf (aemacs--buffer path t)) (text (aemacs--slurp contentfile)))
    (aemacs--commit buf (lambda () (let ((inhibit-read-only t)) (erase-buffer) (insert text))))
    (format "wrote %s (%d lines)%s" (aemacs--rel path)
            (with-current-buffer buf (count-lines (point-min) (point-max))) (if new " [new file]" ""))))

(defun aemacs-insert (file line contentfile)
  "Usage: insert FILE LINE CONTENTFILE - text before LINE (past the end appends)."
  (let ((buf (aemacs--buffer file)) (text (aemacs--slurp contentfile)) (n (aemacs--int line "LINE")))
    (aemacs--commit
     buf
     (lambda ()
       (goto-char (point-min))
       (if (> n (count-lines (point-min) (point-max)))
           (progn (goto-char (point-max)) (unless (or (bobp) (bolp)) (insert "\n")))
         (forward-line (1- (max 1 n))))
       (insert (if (or (string= text "") (string-suffix-p "\n" text)) text (concat text "\n")))))
    (format "inserted before line %d of %s" n (aemacs--rel (aemacs--abs file)))))

(defun aemacs-delete (file from to)
  "Usage: delete FILE FROM TO - delete lines FROM..TO, print them."
  (let ((buf (aemacs--buffer file)) (a (aemacs--int from "FROM")) (b (aemacs--int to "TO")) gone)
    (aemacs--commit
     buf
     (lambda ()
       (let ((total (count-lines (point-min) (point-max))))
         (when (or (< a 1) (> a total) (< b a)) (user-error "bad range %d-%d (file has %d lines)" a b total))
         (goto-char (point-min)) (forward-line (1- a))
         (let ((beg (point)) (end (progn (forward-line (1+ (- (min b total) a))) (point))))
           (setq gone (buffer-substring-no-properties beg end))
           (delete-region beg end)))))
    (format "deleted lines %d-%d of %s:\n%s" a b (aemacs--rel (aemacs--abs file)) gone)))

;;; buffer and file state

(defun aemacs-save (file)
  "Usage: save FILE - write the buffer of FILE to disk."
  (aemacs--save (aemacs--buffer file))
  (format "saved %s" (aemacs--rel (aemacs--abs file))))

(defun aemacs-revert (file)
  "Usage: revert FILE - drop unsaved changes and read FILE from disk."
  (with-current-buffer (find-file-noselect (aemacs--abs file) t)
    (revert-buffer t t t)
    (format "reverted %s" (aemacs--rel buffer-file-name))))

(defun aemacs-buffers ()
  "Usage: buffers - the file buffers this Emacs holds (a batch run has none)."
  (let (rows)
    (dolist (b (buffer-list))
      (with-current-buffer b
        (when buffer-file-name
          (push (format "%s %-14s %9d  %s" (if (buffer-modified-p) "*" " ") major-mode (buffer-size)
                        (aemacs--rel buffer-file-name))
                rows))))
    (if rows (concat (mapconcat #'identity (nreverse rows) "\n") "\n") "(no file buffers open)\n")))

(defun aemacs--diff-strings (old new)
  "Unified diff of the strings OLD and NEW, or nil when equal."
  (let ((a (make-temp-file "aemacs-a-")) (b (make-temp-file "aemacs-b-")))
    (unwind-protect
        (let ((coding-system-for-write 'utf-8-unix))
          (write-region old nil a nil 'silent)
          (write-region new nil b nil 'silent)
          (with-temp-buffer
            (let ((code (call-process "diff" nil t nil "-u" "--label" "before" "--label" "after" a b)))
              (and (/= code 0) (buffer-string)))))
      (delete-file a) (delete-file b))))

(defun aemacs-diff (file)
  "Usage: diff FILE - unified diff of the buffer against the disk."
  (let* ((buf (aemacs--buffer file))
         (disk (aemacs--slurp (buffer-local-value 'buffer-file-name buf)))
         (now (with-current-buffer buf (buffer-substring-no-properties (point-min) (point-max)))))
    (or (aemacs--diff-strings disk now) "(buffer equals disk)\n")))

(defun aemacs-status ()
  "Usage: status - pid, Emacs version, profile folder, loaded profile features."
  (format "pid %d  emacs %s  state %s  features: %s\n" (emacs-pid) emacs-version
          (if (boundp 'aemacs-state-dir) (aemacs--rel aemacs-state-dir) "?")
          (mapconcat #'symbol-name (seq-filter (lambda (f) (string-prefix-p "aemacs-" (symbol-name f))) features) " ")))

;;; limited eval

(defconst aemacs-eval-special
  '(quote function let let* if when unless progn cond and or not dolist setq lambda
    with-current-buffer save-excursion save-restriction)
  "Special forms and macros a model may use in `eval'.")

(defconst aemacs-eval-functions
  '(+ - * / 1+ 1- < > <= >= = /= eq eql equal null car cdr cons list nth nthcdr length append reverse concat substring
    string= string< string-match-p string-prefix-p string-suffix-p string-trim string-join split-string format
    number-to-string string-to-number upcase downcase point point-min point-max goto-char forward-line
    line-number-at-pos buffer-substring-no-properties buffer-size re-search-forward search-forward looking-at
    match-string bobp eobp bolp eolp current-buffer buffer-name count-lines line-beginning-position line-end-position
    file-exists-p file-directory-p file-name-nondirectory file-name-extension buffer-file-name
    aemacs-read aemacs-outline aemacs-grep aemacs-buffers aemacs-diff aemacs-status aemacs-diag-file)
  "Functions `eval' accepts. No process, file write, network, variable lookup by name or higher-order call.")

(defconst aemacs-eval-blocked-variables
  '(process-environment initial-environment exec-path load-path)
  "Variables a form may not read.")

(defun aemacs--eval-check (form)
  "Signal a user error unless every call in FORM is on the allow lists."
  (pcase form
    ((pred symbolp)
     (when (memq form aemacs-eval-blocked-variables) (user-error "eval refused: variable %s" form)))
    ((pred atom) nil)
    (`(quote . ,_) nil)
    (`(function ,(and f (pred symbolp))) (aemacs--eval-check-head f))
    (`(function ,f) (aemacs--eval-check f))
    (`(,(or 'let 'let*) ,binds . ,body)
     (dolist (b binds) (when (consp b) (aemacs--eval-check (cadr b))))
     (mapc #'aemacs--eval-check body))
    (`(dolist (,_ ,lst . ,res) . ,body)
     (mapc #'aemacs--eval-check (cons lst (append res body))))
    (`(lambda ,_ . ,body) (mapc #'aemacs--eval-check body))
    (`(cond . ,clauses) (dolist (c clauses) (mapc #'aemacs--eval-check c)))
    (`(,head . ,args) (aemacs--eval-check-head head) (mapc #'aemacs--eval-check args))))

(defun aemacs--eval-check-head (head)
  (unless (or (memq head aemacs-eval-special) (memq head aemacs-eval-functions))
    (user-error "eval refused: %s is not on the allow list" head)))

(defun aemacs-eval (formfile)
  "Usage: eval FORMFILE - evaluate the forms of FORMFILE (stdin through bin/aemacs) when all calls are allowed."
  (with-temp-buffer
    (insert (aemacs--slurp formfile))
    (goto-char (point-min))
    (let (forms val)
      (condition-case nil (while t (push (read (current-buffer)) forms)) (end-of-file nil))
      (setq forms (nreverse forms))
      (mapc #'aemacs--eval-check forms)
      (dolist (f forms) (setq val (eval f t)))
      val)))

(aemacs-register "read" #'aemacs-read)
(aemacs-register "outline" #'aemacs-outline)
(aemacs-register "grep" #'aemacs-grep)
(aemacs-register "replace" #'aemacs-replace)
(aemacs-register "write" #'aemacs-write)
(aemacs-register "insert" #'aemacs-insert)
(aemacs-register "delete" #'aemacs-delete)
(aemacs-register "save" #'aemacs-save)
(aemacs-register "revert" #'aemacs-revert)
(aemacs-register "buffers" #'aemacs-buffers)
(aemacs-register "diff" #'aemacs-diff)
(aemacs-register "status" #'aemacs-status)
(aemacs-register "eval" #'aemacs-eval)
(aemacs-register "diag" #'aemacs-diag-run 'aemacs-diag)
(aemacs-register "keys" #'aemacs-keys-run 'aemacs-keys)
(aemacs-register "fmt" #'aemacs-shell-fmt 'aemacs-shell)
(aemacs-register "bats" #'aemacs-shell-bats 'aemacs-shell)

(provide 'aemacs-api)
;;; aemacs-api.el ends here
