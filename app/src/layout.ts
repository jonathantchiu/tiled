/** How wide the parts of the window are. */
export const LEFT = { usual: 270, least: 190, most: 460 }
export const RIGHT = { usual: 330, least: 200, most: 620, strip: 46, foldsAt: 130 }
/** The least width at which another chat may be added. */
const ADD = 270

export interface Want {
  /** The width inside the window's outer gaps. */
  total: number
  gap: number
  chats: number
  left: number
  right: number
  shut: boolean
}

const clamp = (v: number, least: number, most: number) => Math.round(Math.max(least, Math.min(v, most)))

/** What fits of what the person chose. A small window shows less, but the choice is kept. */
export function fit(w: Want): { left: number; right: number; shut: boolean } {
  const chats = w.chats * (w.chats > 2 ? 270 : 320) + (w.chats - 1) * w.gap
  const rest = w.total - 2 * w.gap - chats
  const shut = w.shut || rest - LEFT.least < RIGHT.least
  const right = shut ? RIGHT.strip : clamp(w.right, RIGHT.least, Math.min(RIGHT.most, rest - LEFT.least))
  return { left: clamp(w.left, LEFT.least, Math.min(LEFT.most, rest - right)), right, shut }
}

export const MOST_CHATS = 3

/** Whether one more chat fits beside the others, with the rest as small as it gets. */
export const roomForOne = (total: number, gap: number, chats: number): boolean =>
  total - 2 * gap - LEFT.least - RIGHT.strip - chats * gap >= (chats + 1) * ADD

/** Moves the line between two neighbors. `share` is how much of their space the first one gets. */
export function pull(weights: number[], i: number, share: number, width: number): number[] {
  const [a = 1, b = 1] = [weights[i], weights[i + 1]]
  const least = Math.min(0.45, 230 / width)
  const s = Math.max(least, Math.min(1 - least, share))
  return weights.map((w, n) => (n === i ? (a + b) * s : n === i + 1 ? (a + b) * (1 - s) : w))
}
