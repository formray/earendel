// The person's avatar letters and picture, as today (Avatars.swift).

const words = (text: string) => text.split(/[^\p{L}\p{N}]+/u).filter(Boolean);

/** "Ada Rossi" → "AR", "arc" → "A". */
export function initialsFrom(name: string): string {
  const w = words(name);
  const picked = w.length >= 2 ? [w[0]!, w[w.length - 1]!] : w.slice(0, 1);
  return picked.map((x) => [...x][0]!.toUpperCase()).join("");
}

/** What the person typed in the initials field: letters only, at most two. */
export function ownInitials(text: string): string {
  return [...words(text).join("").toUpperCase()].slice(0, 2).join("");
}

/** The picked image cropped to its centre square, 256 px, as a PNG data URL (today's savePersonImage). */
export async function squareAvatar(file: File, side = 256): Promise<string> {
  const img = await createImageBitmap(file);
  const c = document.createElement("canvas");
  c.width = c.height = side;
  const g = c.getContext("2d")!;
  const s = Math.min(img.width, img.height);
  g.drawImage(img, (img.width - s) / 2, (img.height - s) / 2, s, s, 0, 0, side, side);
  return c.toDataURL("image/png");
}
