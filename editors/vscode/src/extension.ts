import * as vscode from "vscode";
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
  TransportKind,
} from "vscode-languageclient/node";

let client: LanguageClient | undefined;

function serverCommand(): string {
  return vscode.workspace
    .getConfiguration("linguaTungga")
    .get<string>("server.path", "lt");
}

function startClient(context: vscode.ExtensionContext): void {
  const serverOptions: ServerOptions = {
    command: serverCommand(),
    args: ["lsp"],
    transport: TransportKind.stdio,
  };
  const clientOptions: LanguageClientOptions = {
    documentSelector: [{ scheme: "file", language: "lingua-tungga" }],
    synchronize: {
      fileEvents: vscode.workspace.createFileSystemWatcher("**/*.lt"),
    },
  };
  client = new LanguageClient(
    "linguaTungga",
    "Lingua Tungga",
    serverOptions,
    clientOptions,
  );
  client.start();
  context.subscriptions.push({ dispose: () => void client?.stop() });
}

export function activate(context: vscode.ExtensionContext): void {
  startClient(context);

  // Formatting is served by `lt lsp` (textDocument/formatting); this command
  // only makes it discoverable from the command palette.
  context.subscriptions.push(
    vscode.commands.registerCommand("linguaTungga.formatDocument", () =>
      vscode.commands.executeCommand("editor.action.formatDocument"),
    ),
  );
}

export function deactivate(): Thenable<void> | undefined {
  return client?.stop();
}
