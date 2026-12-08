;;; lingua-tungga-mode-tests.el --- ERT tests for the Lingua Tungga mode -*- lexical-binding: t; -*-

;; Copyright (C) 2026 gntrees
;; SPDX-License-Identifier: MIT

;;; Commentary:

;; Run with:
;;
;;   emacs -Q --batch -L editors/emacs \
;;     -l editors/emacs/lingua-tungga-mode-tests.el \
;;     -f ert-run-tests-batch-and-exit
;;
;; Loading the mode used to fail with `void-function treesit-font-lock-rules'
;; when `treesit-available-p' was true but `treesit.el' had not been loaded
;; yet (Emacs 30.1). The mode now requires `treesit' itself.

;;; Code:

(require 'ert)

(add-to-list 'load-path
             (file-name-directory (or load-file-name buffer-file-name)))
(require 'lingua-tungga-mode)

(ert-deftest lingua-tungga-mode-loads ()
  "The mode loads whether or not a grammar is installed."
  (should (fboundp 'lingua-tungga-mode))
  (should (eq (assoc-default "demo.lt" auto-mode-alist #'string-match)
              'lingua-tungga-mode)))

(ert-deftest lingua-tungga-font-lock-rules-exist-with-treesit ()
  "Font-lock rules are built without relying on a preloaded `treesit'."
  (when (treesit-available-p)
    (should (listp lingua-tungga--font-lock-rules))))

;;; lingua-tungga-mode-tests.el ends here
