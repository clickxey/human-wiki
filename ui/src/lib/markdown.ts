import DOMPurify from "dompurify";
import { Marked } from "marked";

export interface LinkTarget {
  href: string;
  name: string;
}

const escapeHtml = (s: string) =>
  s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);

/**
 * Renders a page body. `[[Name]]` and `[[Name|text]]` become links to people or
 * groups found in `targets` (matched case-insensitively); unknown names are shown
 * as "missing" so you can spot pages to create. Output is sanitised.
 */
export function renderMarkdown(body: string, targets: Map<string, LinkTarget>): string {
  const marked = new Marked({ gfm: true, breaks: false });
  marked.use({
    extensions: [
      {
        name: "wikilink",
        level: "inline",
        start: (src: string) => src.indexOf("[["),
        tokenizer(src: string) {
          const m = /^\[\[([^\]\n|]+)(?:\|([^\]\n]+))?\]\]/.exec(src);
          if (!m) return undefined;
          return { type: "wikilink", raw: m[0], target: m[1].trim(), text: (m[2] ?? m[1]).trim() };
        },
        renderer(token) {
          const found = targets.get(String(token.target).toLowerCase());
          const text = escapeHtml(String(token.text));
          return found
            ? `<a class="wikilink" href="${escapeHtml(found.href)}">${text}</a>`
            : `<span class="wikilink missing" title="No page yet">${text}</span>`;
        },
      },
    ],
  });
  // Template headings with nothing written under them yet are left out of the page.
  const tokens = marked.lexer(body);
  const next = (i: number) => tokens.slice(i + 1).find((t) => t.type !== "space");
  const kept = tokens.filter((tok, i) => {
    if (tok.type !== "heading") return true;
    const n = next(i);
    return !!n && !(n.type === "heading" && (n as { depth: number }).depth <= (tok as { depth: number }).depth);
  });
  const html = marked.parser(Object.assign(kept, { links: tokens.links }));
  return DOMPurify.sanitize(html, {
    FORBID_TAGS: ["style", "iframe", "form", "input", "img"],
    FORBID_ATTR: ["style"],
  });
}
