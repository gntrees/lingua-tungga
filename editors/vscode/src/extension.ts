import * as cp from "child_process";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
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
  const command = serverCommand();
  const serverOptions: ServerOptions = {
    command,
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

async function formatDocument(document: vscode.TextDocument): Promise<string> {
  if (document.isUntitled) {
    throw new Error("save the file before formatting");
  }
  // `lt fmt` works on files, so the buffer is written to a temporary sibling.
  const temp = path.join(
    os.tmpdir(),
    `lt-fmt-${process.pid}-${Date.now()}.lt`,
  );
  fs.writeFileSync(temp, document.getText(), "utf8");
  try {
    await new Promise<void>((resolve, reject) => {
      cp.execFile(
        serverCommand(),
        ["fmt", temp],
        { maxBuffer: 16 * 1024 * 1024 },
        (error, _stdout, stderr) => {
          if (error) {
            reject(new Error(stderr.trim() || error.message));
          } else {
            resolve();
          }
        },
      );
    });
    return fs.readFileSync(temp, "utf8");
  } finally {
    fs.rmSync(temp, { force: true });
  }
}

export function activate(context: vscode.ExtensionContext): void {
  startClient(context);

  context.subscriptions.push(
    vscode.commands.registerCommand(
      "linguaTungga.formatDocument",
      async () => {
        const editor = vscode.window.activeTextEditor;
        if (!editor || editor.document.languageId !== "lingua-tungga") {
          return;
        }
        const formatted = await formatDocument(editor.document);
        const fullRange = new vscode.Range(
          editor.document.positionAt(0),
          editor.document.positionAt(editor.document.getText().length),
        );
        await editor.edit((edit) => edit.replace(fullRange, formatted));
      },
    ),
  );

  context.subscriptions.push(
    vscode.languages.registerDocumentFormattingEditProvider(
      { scheme: "file", language: "lingua-tungga" },
      {
        async provideDocumentFormattingEdits(document) {
          const formatted = await formatDocument(document);
          return [
            vscode.TextEdit.replace(
              new vscode.Range(
                document.positionAt(0),
                document.positionAt(document.getText().length),
              ),
              formatted,
            ),
          ];
        },
      },
    ),
  );
}

export function deactivate(): Thenable<void> | undefined {
  return client?.stop();
}
