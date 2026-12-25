;;; sample.el --- fixture for aemacs tests  -*- lexical-binding: t; -*-

(defun sample-add (a b)
  "Add A and B."
  (+ a b))

(defun sample-twice (x)
  "Twice X."
  (* 2 x))

(defun sample-unused ()
  "Calls a function that does not exist."
  (sample-missing-function 1))

(provide 'sample)
;;; sample.el ends here
