import type { QuestionRequest } from "../types/question"

export type QuestionForm = {
  id: string
  sessionID: string
  title?: string
  fields?: ReadonlyArray<{
    key: string
    type?: string
    custom?: boolean
    title?: string
    description?: string
    options?: ReadonlyArray<{ label?: string; value?: string; description?: string }>
  }>
  metadata?: Record<string, unknown>
}

/** Official question tool forms (`metadata.kind === "question"`). Other forms stay on FormCard. */
export function isQuestionFormMetadata(metadata: unknown): boolean {
  return !!metadata
    && typeof metadata === "object"
    && !Array.isArray(metadata)
    && (metadata as { kind?: unknown }).kind === "question"
}

function toolCallFromQuestionLike(item: QuestionForm): QuestionRequest["tool"] | undefined {
  const metadataTool = item.metadata
    && typeof item.metadata.tool === "object"
    && item.metadata.tool
    && !Array.isArray(item.metadata.tool)
    ? item.metadata.tool as { messageID?: unknown; id?: unknown }
    : undefined
  const messageID = metadataTool?.messageID
  if (typeof messageID !== "string" || !messageID) return undefined
  const callID = typeof metadataTool?.id === "string" ? metadataTool.id : ""
  return { messageID, callID }
}

function questionsFromFormFields(item: QuestionForm): QuestionRequest["questions"] {
  const fields = item.fields
  if (!fields || fields.length === 0) {
    const title = typeof item.title === "string" && item.title.length > 0 ? item.title : "Form"
    return [{ question: title, header: title, options: [] }]
  }
  return fields.map((field) => {
    const header = (typeof field.title === "string" && field.title.length > 0)
      ? field.title
      : field.key
    const question = (typeof field.description === "string" && field.description.length > 0)
      ? field.description
      : (typeof item.title === "string" && item.title.length > 0 ? item.title : header)
    const options = (field.options ?? []).map((option) => ({
      label: option.label || option.value || "",
      description: typeof option.description === "string" ? option.description : "",
    })).filter((option) => option.label.length > 0)
    return {
      question,
      header,
      options,
      ...(field.custom === false ? { custom: false } : {}),
      ...(field.type === "multiselect" ? { multiple: true as const } : {}),
    }
  })
}

export function questionRequestFromForm(item: QuestionForm): QuestionRequest {
  const questions = questionsFromFormFields(item)
  const tool = toolCallFromQuestionLike(item)
  return {
    id: item.id,
    sessionID: item.sessionID,
    questions,
    ...(tool ? { tool } : {}),
  }
}

/** Build session.form.reply answers with the authoritative field keys and value types. */
export function answersToFormAnswer(
  answers: string[][],
  fields: NonNullable<QuestionForm["fields"]>,
): Record<string, string | number | boolean | string[]> {
  const answer: Record<string, string | number | boolean | string[]> = {}
  for (let index = 0; index < fields.length; index += 1) {
    const field = fields[index]
    const values = (answers[index] ?? []).map((value) =>
      field.options?.find((option) => (option.label || option.value) === value)?.value ?? value)
    const value = values[0] ?? ""
    if (field.type === "multiselect") answer[field.key] = values
    else if (field.type === "number" || field.type === "integer") {
      const number = Number(value)
      if (!value.trim() || !Number.isFinite(number) || (field.type === "integer" && !Number.isInteger(number))) {
        throw new Error(`Invalid numeric answer for ${field.key}`)
      }
      answer[field.key] = number
    } else if (field.type === "boolean") {
      if (value !== "true" && value !== "false") throw new Error(`Invalid boolean answer for ${field.key}`)
      answer[field.key] = value === "true"
    } else answer[field.key] = value
  }
  // Extra answer rows without field keys are ignored; form schema owns keys.
  return answer
}
