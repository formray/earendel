/**
 * Single-dollar inline math by Pandoc's rule, as Arc writes it ($n$): the opening `$` is followed by a
 * non-space, the closing `$` follows a non-space and is not followed by a digit. Prices ("$5 and $10")
 * stay text. Rewritten to `$$…$$`, which remark-math reads as inline math inside a line; code is untouched.
 */
export function dollarMath(md: string): string {
  return md
    .split(/(```[\s\S]*?(?:```|$)|`[^`\n]*`)/g)
    .map((piece, i) => (i % 2 ? piece : piece.replace(/(?<![\\$])\$(?=[^\s$])([^$\n]*?[^\s\\$])\$(?![\d$])/g, "$$$$$1$$$$")))
    .join("");
}
