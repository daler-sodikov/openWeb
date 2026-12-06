// The small colored badge with the project's initials in the top bar. Both
// the letters and the color come from the name alone, so a project always
// looks the same.

/** How many colors the badge cycles through (`topbar-badge-0` ... in topbar.css). */
export const BADGE_COLORS = 6;

/** Up to two letters: the first of the first two words, or the first two letters of one word. */
export function projectInitials(name: string): string {
  const words = name.split(/[^\p{L}\p{N}]+/u).filter((word) => word.length > 0);
  const [first, second] = words.map((word) => Array.from(word));
  if (!first) return "";
  const letters = second ? [first[0], second[0]] : first.slice(0, 2);
  return letters.join("").toUpperCase();
}

/** Which of the badge colors the name gets (FNV-1a over the UTF-16 units, so it is stable). */
export function badgeIndex(name: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < name.length; i++) {
    hash ^= name.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash % BADGE_COLORS;
}
