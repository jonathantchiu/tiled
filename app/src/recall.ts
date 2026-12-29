export interface Draft {
  text: string
  skill: string | null
}

export interface Recall {
  /** The message to show instead: -1 is an older one, 1 a newer one. null when there is none. */
  step(now: Draft, by: -1 | 1): Draft | null
  /** Whether this is a recalled message that nobody changed. */
  showing(now: Draft): boolean
  /** Call when a message was sent. */
  reset(): void
}

const same = (a: Draft, b: Draft) => a.text === b.text && a.skill === b.skill

/** Goes through the messages that were sent, oldest first, and back to what was typed. */
export function recall(sent: () => Draft[]): Recall {
  /** The sent messages, then the draft. */
  let list: Draft[] = []
  let at = 0
  const showing = (now: Draft) => at < list.length - 1 && same(list[at]!, now)
  return {
    showing,
    step(now, by) {
      if (!showing(now)) {
        if (by === 1) return null
        list = [...sent().filter((d, i, all) => !i || !same(d, all[i - 1]!)), now]
        at = list.length - 1
      }
      const next = list[at + by]
      if (next) at += by
      return next ?? null
    },
    reset() {
      list = []
      at = 0
    },
  }
}
