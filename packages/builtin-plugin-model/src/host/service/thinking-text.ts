import type { GenerateOptions, StreamChunk } from 'dsh-tauri'

const OPEN = '<thinking>'
const CLOSE = '</thinking>'

interface TextState {
  mode: 'text' | 'reasoning'
  pending: string
  outputIndex?: number
  text: string
}

export async function* splitThinkingText(
  options: GenerateOptions,
  stream: AsyncIterable<StreamChunk>,
): AsyncIterable<StreamChunk> {
  if (!isGptRequest(options)) {
    yield* stream
    return
  }
  const states = new Map<number, TextState>()
  const sourceOrder = new Map<number, number>()
  const nativeIndexes = new Map<number, number>()
  const outputOrigins: Array<{ source: number, type: 'text' | 'reasoning' | 'tool-call' }> = []
  let nextIndex = 0
  function state(index: number): TextState {
    let value = states.get(index)
    if (value === undefined) {
      value = { mode: 'text', pending: '', text: '' }
      states.set(index, value)
    }
    return value
  }
  function emit(index: number, text: string, mode: 'text' | 'reasoning'): StreamChunk[] {
    if (text.length === 0)
      return []
    const current = state(index)
    const chunks: StreamChunk[] = []
    if (current.outputIndex === undefined || current.mode !== mode) {
      if (current.outputIndex !== undefined) {
        chunks.push({ type: 'block-end', index: current.outputIndex, block: { type: current.mode, text: current.text } })
      }
      current.mode = mode
      current.text = ''
      current.outputIndex = nextIndex++
      outputOrigins[current.outputIndex] = { source: index, type: mode }
      chunks.push({ type: 'block-start', index: current.outputIndex, blockType: mode })
    }
    current.text += text
    chunks.push(mode === 'text'
      ? { type: 'text-delta', index: current.outputIndex, text }
      : { type: 'reasoning-delta', index: current.outputIndex, text })
    return chunks
  }
  function flush(index: number, incoming = '', final = false): StreamChunk[] {
    const current = state(index)
    current.pending += incoming
    const chunks: StreamChunk[] = []
    while (current.pending.length > 0) {
      const marker = current.mode === 'text' ? OPEN : CLOSE
      const markerIndex = current.pending.indexOf(marker)
      if (markerIndex >= 0) {
        chunks.push(...emit(index, current.pending.slice(0, markerIndex), current.mode))
        if (current.outputIndex !== undefined) {
          chunks.push({ type: 'block-end', index: current.outputIndex, block: { type: current.mode, text: current.text } })
          current.outputIndex = undefined
        }
        current.mode = current.mode === 'text' ? 'reasoning' : 'text'
        current.pending = current.pending.slice(markerIndex + marker.length)
        continue
      }
      let held = 0
      if (!final) {
        for (let length = Math.min(marker.length - 1, current.pending.length); length > 0; length--) {
          if (marker.startsWith(current.pending.slice(-length))) {
            held = length
            break
          }
        }
      }
      const safe = current.pending.length - held
      if (safe > 0) {
        chunks.push(...emit(index, current.pending.slice(0, safe), current.mode))
        current.pending = current.pending.slice(safe)
        continue
      }
      break
    }
    return chunks
  }
  function nativeIndex(index: number, type: 'reasoning' | 'tool-call'): number {
    if (!sourceOrder.has(index))
      sourceOrder.set(index, sourceOrder.size)
    const known = nativeIndexes.get(index)
    if (known !== undefined)
      return known
    const outputIndex = nextIndex++
    nativeIndexes.set(index, outputIndex)
    outputOrigins[outputIndex] = { source: index, type }
    return outputIndex
  }
  try {
    for await (const chunk of stream) {
      switch (chunk.type) {
        case 'block-start': {
          if (!sourceOrder.has(chunk.index))
            sourceOrder.set(chunk.index, sourceOrder.size)
          if (chunk.blockType === 'text') {
            states.set(chunk.index, { mode: 'text', pending: '', text: '' })
            break
          }
          const index = nativeIndex(chunk.index, chunk.blockType === 'tool-call' ? 'tool-call' : 'reasoning')
          yield { ...chunk, index }
          break
        }
        case 'text-delta':
          if (!sourceOrder.has(chunk.index))
            sourceOrder.set(chunk.index, sourceOrder.size)
          for (const part of flush(chunk.index, chunk.text)) yield part
          break
        case 'block-end': {
          if (!sourceOrder.has(chunk.index))
            sourceOrder.set(chunk.index, sourceOrder.size)
          const current = states.get(chunk.index)
          if (current === undefined || chunk.block.type !== 'text') {
            const index = chunk.block.type === 'text' ? chunk.index : nativeIndex(chunk.index, chunk.block.type === 'tool-call' ? 'tool-call' : 'reasoning')
            yield { ...chunk, index }
            break
          }
          for (const part of flush(chunk.index, '', true)) yield part
          if (current.outputIndex !== undefined) {
            yield { type: 'block-end', index: current.outputIndex, block: { type: current.mode, text: current.text } }
          }
          else if (current.mode === 'text' && current.pending.length === 0) {
            const outputIndex = nextIndex++
            outputOrigins[outputIndex] = { source: chunk.index, type: 'text' }
            yield { type: 'block-start', index: outputIndex, blockType: 'text' }
            yield { type: 'block-end', index: outputIndex, block: { type: 'text', text: '' } }
          }
          states.delete(chunk.index)
          break
        }
        case 'reasoning-delta': {
          const index = nativeIndex(chunk.index, 'reasoning')
          outputOrigins[index] = { source: chunk.index, type: 'reasoning' }
          yield { ...chunk, index }
          break
        }
        case 'tool-call-delta': {
          const index = nativeIndex(chunk.index, 'tool-call')
          yield { ...chunk, index }
          break
        }
        case 'finish': {
          for (const [index, current] of states) {
            for (const part of flush(index, '', true)) yield part
            if (current.outputIndex !== undefined)
              yield { type: 'block-end', index: current.outputIndex, block: { type: current.mode, text: current.text } }
          }
          states.clear()
          const replay = chunk.replayState
          if (replay?.blocks === undefined) {
            yield chunk
            break
          }
          yield {
            ...chunk,
            replayState: {
              response: replay.response,
              blocks: outputOrigins.map(({ source, type }) => {
                const metadata = replay.blocks?.[sourceOrder.get(source) ?? -1]
                if (metadata !== undefined && typeof metadata === 'object' && metadata !== null
                  && 'type' in metadata && metadata.type === type) {
                  return metadata
                }
                return { type }
              }),
            },
          }
          break
        }
        default:
          yield chunk
          break
      }
    }
  }
  catch (error: unknown) {
    for (const [index, current] of states) {
      for (const part of flush(index, '', true)) yield part
      if (current.outputIndex !== undefined)
        yield { type: 'block-end', index: current.outputIndex, block: { type: current.mode, text: current.text } }
    }
    throw error
  }
}

function isGptRequest(options: GenerateOptions): boolean {
  return /^(?:gpt|chatgpt)(?:[-_.]|$)/i.test(options.model)
}
