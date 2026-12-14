import { syntaxTree } from "@codemirror/language";
import type { EditorView } from "@codemirror/view";

import { letters, type Block, type Kind } from "@/components/editor/scrollSync";

// Kept beside the source view rather than in scrollSync, so that the page
// which never opens it does not carry CodeMirror's language packages.

const sourceKinds: Record<string, Kind> = {
  Paragraph: "text",
  ATXHeading1: "heading",
  ATXHeading2: "heading",
  ATXHeading3: "heading",
  ATXHeading4: "heading",
  ATXHeading5: "heading",
  ATXHeading6: "heading",
  SetextHeading1: "heading",
  SetextHeading2: "heading",
  BulletList: "list",
  OrderedList: "list",
  FencedCode: "code",
  CodeBlock: "code",
  Blockquote: "quote",
  HorizontalRule: "rule",
  Table: "table",
};

/**
 * sourceBlocks reads the blocks of the markdown itself, from the syntax tree
 * the source view already keeps. Only markup is stripped from their text: the
 * letters that are left are the ones the page shows.
 */
export function sourceBlocks(view: EditorView): Block[] {
  const blocks: Block[] = [];
  for (let node = syntaxTree(view.state).topNode.firstChild; node; node = node.nextSibling) {
    const raw = view.state.doc.sliceString(node.from, Math.min(node.to, node.from + 300));
    let kind = sourceKinds[node.name] ?? "other";
    // The source view reads plain CommonMark, which has no tables.
    if (kind === "text" && raw.startsWith("|")) kind = "table";
    const text = letters(
      raw
        .replace(/^\s*(`{3,}|~{3,}).*\n?/, "")
        .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
        .replace(/\]\([^)]*\)/g, "]")
        .replace(/^\s*(?:[-*+]|\d+[.)])\s+(?:\[[ xX]\]\s+)?/gm, "")
        .replace(/^\s*>\s?/gm, "")
        .replace(/^#{1,6}\s+/gm, ""),
    );
    if (kind === "text" && text === "" && /^!\[/.test(raw)) kind = "image";
    blocks.push({ kind, text, top: view.documentTop + view.lineBlockAt(node.from).top });
  }
  return blocks;
}
