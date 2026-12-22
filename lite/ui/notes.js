// A release's notes (Markdown) as plain text blocks, never HTML: headings,
// bullets, paragraphs. Used by the update pop-up and Settings › About.
window.renderNotes = (box, md) => {
  const plain = s => s
    .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/(\*\*|__|`)/g, "")
    .replace(/(^|\s)[*_]([^*_]+)[*_](?=\s|$|[.,;:!?])/g, "$1$2")
    .trim();
  const blocks = [];
  for (const raw of String(md || "").split(/\r?\n/)) {
    const line = raw.trim().replace(/^>\s?/, "");
    // Rules, raw HTML and the "# …" title are left out.
    if (!line || /^(-{3,}|\*{3,})$/.test(line) || line.startsWith("<") || /^#\s/.test(line)) continue;
    const h = line.match(/^#{1,6}\s+(.*)$/);
    const li = line.match(/^(?:[-*+]|\d+\.)\s+(.*)$/);
    const text = plain(h?.[1] ?? li?.[1] ?? line);
    if (text) blocks.push([h ? "h" : li ? "li" : "", text]);
  }
  box.replaceChildren(...(blocks.length ? blocks : [["", "No notes for this version."]]).map(([kind, text]) => {
    const p = document.createElement("p");
    p.className = kind;
    p.textContent = text;
    return p;
  }));
};
