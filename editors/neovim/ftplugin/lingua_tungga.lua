local ft = vim.bo.filetype
if ft ~= "lingua-tungga" then
  return
end

vim.bo.commentstring = "// %s"
vim.bo.expandtab = true
vim.bo.shiftwidth = 2
vim.bo.softtabstop = 2
vim.bo.tabstop = 2

-- Start `lt lsp` once per project. `root_markers` mirrors the CLI's own idea of
-- a project: a lockfile, a runtimes dir, or the git worktree.
local function start_lsp()
  local root = vim.fs.root(0, { "lt.lock", "vendor", ".git" })
  if not root then
    return
  end
  local bufname = vim.api.nvim_buf_get_name(0)
  local already = false
  for _, client in ipairs(vim.lsp.get_clients({ name = "lingua_tungga" })) do
    if client.config.root_dir == root then
      already = true
    end
  end
  if already then
    return
  end
  vim.lsp.start({
    name = "lingua_tungga",
    cmd = { "lt", "lsp" },
    root_dir = root,
    on_attach = function(client, bufnr)
      vim.keymap.set("n", "K", vim.lsp.buf.hover, { buffer = bufnr, desc = "Hover type" })
      vim.keymap.set("n", "gd", vim.lsp.buf.definition, { buffer = bufnr, desc = "Go to definition" })
      vim.keymap.set("n", "<leader>lf", function()
        vim.cmd("silent !lt fmt %")
        vim.cmd("edit!")
      end, { buffer = bufnr, desc = "Format buffer with lt fmt" })
    end,
  })
  -- Silence the unused-variable lint for `bufname`; kept for debugger users.
  local _ = bufname
end

start_lsp()
