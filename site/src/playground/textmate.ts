import * as monaco from "monaco-editor/editor/editor.api";
import oniguruma from "vscode-oniguruma";
import vsctm from "vscode-textmate";
import onigWasmUrl from "vscode-oniguruma/release/onig.wasm?url";
import grammarRaw from "./grammar.generated.json";

class TextMateState implements monaco.languages.IState {
  constructor(readonly ruleStack: vsctm.StateStack) {}

  clone(): TextMateState {
    return new TextMateState(this.ruleStack);
  }

  equals(other: monaco.languages.IState): boolean {
    return (
      other instanceof TextMateState &&
      vsctm.diffStateStacksRefEq(this.ruleStack, other.ruleStack)
    );
  }
}

const scopeTypes: Array<[string, string]> = [
  ["comment", "comment"],
  ["string", "string"],
  ["constant.numeric", "number"],
  ["constant.language", "constant"],
  ["constant.character", "string"],
  ["keyword.operator", "operator"],
  ["keyword", "keyword"],
  ["storage", "keyword"],
  ["entity.name.type", "type"],
  ["support.type", "type"],
  ["entity.name.function", "function"],
  ["variable", "variable"],
  ["punctuation", "delimiter"],
];

function tokenType(scopes: string[]): string {
  for (let index = scopes.length - 1; index >= 0; index -= 1) {
    const scope = scopes[index];
    const match = scopeTypes.find(([prefix]) => scope.startsWith(prefix));
    if (match) return match[1];
  }
  return "";
}

let registration: Promise<void> | undefined;

export function registerLinguaTungga(): Promise<void> {
  registration ??= (async () => {
    const wasm = await fetch(onigWasmUrl).then((response) => response.arrayBuffer());
    await oniguruma.loadWASM(wasm);

    const registry = new vsctm.Registry({
      onigLib: Promise.resolve({
        createOnigScanner: (patterns) => new oniguruma.OnigScanner(patterns),
        createOnigString: (value) => new oniguruma.OnigString(value),
      }),
      loadGrammar: async () =>
        vsctm.parseRawGrammar(
          JSON.stringify(grammarRaw),
          "lingua-tungga.tmLanguage.json",
        ),
    });

    const grammar = await registry.loadGrammar("source.lingua-tungga");
    if (!grammar) throw new Error("could not load the Lingua Tungga TextMate grammar");

    monaco.languages.register({ id: "lingua-tungga", extensions: [".lt"] });
    const provider = {
      getInitialState: () => new TextMateState(vsctm.INITIAL),
      tokenize: (line: string, state: monaco.languages.IState) => {
        const result = grammar.tokenizeLine(line, (state as TextMateState).ruleStack);
        return {
          tokens: result.tokens.map((token) => ({
            startIndex: token.startIndex,
            scopes: tokenType(token.scopes),
          })),
          endState: new TextMateState(result.ruleStack),
        };
      },
    };
    monaco.languages.setTokensProvider("lingua-tungga", provider);

    monaco.editor.defineTheme("lingua-dark", {
      base: "vs-dark",
      inherit: true,
      rules: [
        { token: "comment", foreground: "7f9186", fontStyle: "italic" },
        { token: "keyword", foreground: "8fd6b4" },
        { token: "string", foreground: "e4c58a" },
        { token: "number", foreground: "e5a48d" },
        { token: "constant", foreground: "d6b4ef" },
        { token: "type", foreground: "a9c7ee" },
        { token: "function", foreground: "d8e8ff" },
        { token: "variable", foreground: "e7efe9" },
        { token: "operator", foreground: "9fb3a8" },
        { token: "delimiter", foreground: "9fb3a8" },
      ],
      colors: {
        "editor.background": "#111713",
        "editor.foreground": "#e7efe9",
        "editorLineNumber.foreground": "#516158",
        "editorLineNumber.activeForeground": "#9fb3a8",
        "editor.selectionBackground": "#244b3a",
        "editor.inactiveSelectionBackground": "#1b352a",
        "editor.lineHighlightBackground": "#18221c",
        "editorCursor.foreground": "#8fd6b4",
        "editorIndentGuide.background1": "#1f2a22",
        "editorIndentGuide.activeBackground1": "#31443a",
      },
    });
  })();

  return registration;
}
