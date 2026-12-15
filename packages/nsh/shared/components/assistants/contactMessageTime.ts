type DatedContactMessage = { messageID: string; createdAt: number; status: string; parts: readonly ({ type: 'text'; text: string } | { type: 'file' | 'card' })[] }

export const sameContactLocalDay = (left: Date, right: Date) => (
  left.getFullYear() === right.getFullYear()
  && left.getMonth() === right.getMonth()
  && left.getDate() === right.getDate()
)

export function getContactTimeSeparators(messages: readonly DatedContactMessage[]): Map<string, number> {
  const separators = new Map<string, number>()
  let previous: Date | null = null
  for (const message of messages) {
    const visible = message.status === 'error' || message.status === 'failed'
      || message.parts.some((part) => part.type !== 'text'
        || (part.text.trim() && !part.text.trim().startsWith('gcode.settle.') && !part.text.trim().startsWith('oc.settle.')))
    if (!visible) continue
    const date = new Date(message.createdAt)
    if (!Number.isFinite(date.getTime())) continue
    if (!previous || !sameContactLocalDay(previous, date)) {
      separators.set(message.messageID, message.createdAt)
    }
    previous = date
  }
  return separators
}
