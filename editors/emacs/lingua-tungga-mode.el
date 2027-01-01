;;; lingua-tungga-mode.el --- Major mode for Lingua Tungga  -*- lexical-binding: t; -*-

;; Copyright (C) 2026 gntrees
;; SPDX-License-Identifier: MIT
;; Version: 0.1.0
;; Package-Requires: ((emacs "29.1"))
;; Keywords: languages

;;; Commentary:

;; Tree-sitter major mode for Lingua Tungga, plus Eglot wiring for `lt lsp`.
;;
;; Install the grammar once:
;;
;;   (add-to-list 'treesit-language-source-alist
;;                '(lingua-tungga "https://github.com/gntrees/tree-sitter-lingua-tungga"))
;;   M-x treesit-install-language-grammar RET lingua-tungga RET
;;
;; Then require this file and open a .lt buffer.

;;; Code:

(require 'treesit nil t)

(defgroup lingua-tungga nil
  "Support for the Lingua Tungga language."
  :group 'languages)

(defcustom lingua-tungga-server-command '("lt" "lsp")
  "Command used to start the Lingua Tungga language server."
  :type '(repeat string)
  :group 'lingua-tungga)

(defun lingua-tungga--treesit-available-p ()
  "Return non-nil when a Lingua Tungga tree-sitter parser can be loaded."
  (and (treesit-available-p)
       (treesit-language-available-p 'lingua-tungga)))

(defvar lingua-tungga--font-lock-rules
  (when (treesit-available-p)
    (treesit-font-lock-rules
     :language 'lingua-tungga
     :feature 'comment
     '((comment) @font-lock-comment-face)

     :language 'lingua-tungga
     :feature 'keyword
     '(["package" "expose" "use" "api" "abi" "struct" "enum"
        "return" "if" "else" "for" "in" "while" "match"]
       @font-lock-keyword-face
       ;; `test` and `handle` are contextual after `::`; `to` is contextual
       ;; only in exposure clauses; `as` is contextual in alias positions; and
       ;; `embed` is a contextual field marker. Highlight them only in those
       ;; positions.
       (test_declaration "test" @font-lock-keyword-face)
       (handle_declaration "handle" @font-lock-keyword-face)
       (exposure_declaration "to" @font-lock-keyword-face)
       (use_spec "as" @font-lock-keyword-face)
       (use_item "as" @font-lock-keyword-face)
       (destructure_item "as" @font-lock-keyword-face)
       (embed) @font-lock-keyword-face
       ;; `break` and `continue` are the whole statement node, not visible
       ;; anonymous tokens, so they cannot be listed as strings above.
       (break_statement) @font-lock-keyword-face
       (continue_statement) @font-lock-keyword-face)

     :language 'lingua-tungga
     :feature 'definition
     '((function_declaration (identifier) @font-lock-function-name-face)
       (test_declaration (identifier) @font-lock-function-name-face)
       (struct_declaration (identifier) @font-lock-type-face)
       (enum_declaration (identifier) @font-lock-type-face)
       (handle_declaration (identifier) @font-lock-type-face)
       (variant (identifier) @font-lock-constant-face)
       (field (identifier) @font-lock-property-name-face)
       (parameter (identifier) @font-lock-variable-name-face)
       (lambda_parameter (identifier) @font-lock-variable-name-face)
       (binding_statement (identifier) @font-lock-variable-name-face)
       (binding_declaration (identifier) @font-lock-variable-name-face)
       (destructure_item (identifier) @font-lock-variable-name-face)
       (for_statement (identifier) @font-lock-variable-name-face))

     :language 'lingua-tungga
     :feature 'type
     '((primitive_type) @font-lock-builtin-face
       (named_type (type_path (identifier) @font-lock-type-face))
       (generic_type (type_path (identifier) @font-lock-type-face))
       (generics (identifier) @font-lock-type-face))

     :language 'lingua-tungga
     :feature 'constant
     '((boolean) @font-lock-constant-face
       (none) @font-lock-constant-face
       (decimal) @font-lock-number-face
       (integer) @font-lock-number-face)

     :language 'lingua-tungga
     :feature 'string
     '((string) @font-lock-string-face
       (interpolation "${" @font-lock-preprocessor-face))

     :language 'lingua-tungga
     :feature 'operator
     '(["->" "=>" "?" "::" ":=" "==" "!=" "<=" ">=" "&&" "||" "<<" ">>" "&" "|" "^" "~" "+" "-" "*" "/" "%"]
       @font-lock-operator-face))))

(defvar lingua-tungga--indent-rules
  (when (treesit-available-p)
    `((lingua-tungga
       ((node-is "}") parent-bol 0)
       ((node-is ")") parent-bol 0)
       ((node-is "]") parent-bol 0)
       ((parent-is "block") parent-bol lingua-tungga-indent-offset)
       ((parent-is "package_declaration") parent-bol lingua-tungga-indent-offset)
       ((parent-is "struct_declaration") parent-bol lingua-tungga-indent-offset)
       ((parent-is "enum_declaration") parent-bol lingua-tungga-indent-offset)
       ((parent-is "test_declaration") parent-bol lingua-tungga-indent-offset)))))

(defcustom lingua-tungga-indent-offset 2
  "Indentation step for Lingua Tungga."
  :type 'integer
  :group 'lingua-tungga)

;;;###autoload
(define-derived-mode lingua-tungga-mode prog-mode "Lingua Tungga"
  "Major mode for editing Lingua Tungga source files."
  :group 'lingua-tungga
  (setq-local comment-start "// ")
  (setq-local comment-end "")
  (setq-local comment-start-skip "//+ *")
  (setq-local treesit-font-lock-feature-list
              '((comment keyword definition)
                (type constant string)
                (operator)))

  (when (lingua-tungga--treesit-available-p)
    (setq-local treesit-font-lock-settings lingua-tungga--font-lock-rules)
    (setq-local treesit-simple-indent-rules lingua-tungga--indent-rules)
    (treesit-parser-create 'lingua-tungga)
    (treesit-major-mode-setup)))

;;;###autoload
(add-to-list 'auto-mode-alist '("\\.lt\\'" . lingua-tungga-mode))

(with-eval-after-load 'eglot
  (add-to-list 'eglot-server-programs
               `(lingua-tungga-mode . ,lingua-tungga-server-command)))

(provide 'lingua-tungga-mode)

;;; lingua-tungga-mode.el ends here
