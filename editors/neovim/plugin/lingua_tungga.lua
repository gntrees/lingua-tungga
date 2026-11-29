-- Filetype detection for Lingua Tungga. Highlighting needs the tree-sitter
-- parser from editors/tree-sitter-lingua-tungga (see editors/README.md);
-- diagnostics/hover/definition come from `lt lsp` through Neovim's built-in
-- LSP client.
if vim.g.loaded_lingua_tungga then
  return
end
vim.g.loaded_lingua_tungga = true

vim.filetype.add({
  extension = { lt = "lingua-tungga" },
})

-- The grammar is named `lingua_tungga` (an identifier), the filetype
-- `lingua-tungga` (it may contain a dash).
pcall(vim.treesitter.language.register, "lingua_tungga", "lingua-tungga")
