import { StreamLanguage } from "@codemirror/language";

const keywords = new Set([
  "package",
  "export",
  "struct",
  "enum",
  "fn",
  "test",
  "let",
  "mut",
  "return",
  "if",
  "else",
  "for",
  "in",
  "while",
  "match",
  "import",
  "from",
  "as",
  "true",
  "false",
  "None",
  "embed",
]);

/**
 * A small stream tokenizer for Lingua Tungga. It intentionally covers the
 * surface the playground shows: comments, strings, templates, numbers,
 * keywords, type names, and punctuation. It is not a parser.
 */
export const ltLanguage = StreamLanguage.define({
  startState() {
    return { blockComment: false };
  },
  token(stream, state) {
    if (state.blockComment) {
      if (stream.skipTo("*/")) {
        stream.match("*/");
        state.blockComment = false;
      } else {
        stream.skipToEnd();
      }
      return "comment";
    }

    if (stream.eatSpace()) return null;

    if (stream.match("//")) {
      stream.skipToEnd();
      return "comment";
    }

    if (stream.match("/*")) {
      state.blockComment = true;
      return "comment";
    }

    if (stream.match(/^"(?:[^"\\]|\\.)*"?/)) return "string";
    if (stream.match(/^`(?:[^`\\]|\\.)*`?/)) return "string";
    if (stream.match(/^'[^']*'?/)) return "string";

    if (stream.match(/^\d[\d_]*(?:\.\d+)?/)) return "number";

    if (stream.match(/^[A-Za-z_][A-Za-z0-9_]*/)) {
      const word = stream.current();
      if (keywords.has(word)) return "keyword";
      if (/^[A-Z]/.test(word)) return "typeName";
      return "variableName";
    }

    if (stream.match(/^(->|=>|==|!=|<=|>=|&&|\|\||\?)/)) return "operator";
    stream.next();
    return null;
  },
});
