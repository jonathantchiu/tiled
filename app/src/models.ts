export const MODELS = [
  { id: 'muse-glimmer-1.5-30b-uncensored', name: 'muse 1.5', short: 'muse', about: 'smarter, about 13 tok/s' },
  { id: 'qwen4-35b-a3b-uncensored-heretic-v3', name: 'qwen4', short: 'qwen4', about: 'faster, about 45 tok/s' },
] as const
export type Model = (typeof MODELS)[number]
export const [MUSE, QWEN] = MODELS
export const modelOf = (id: string): Model => MODELS.find(m => m.id === id) ?? MUSE
