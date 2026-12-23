import type { GenerateOptions, StreamChunk } from 'dsh-tauri'
import { describe, expect, it } from 'vitest'
import { splitThinkingText } from './thinking-text'

const options: GenerateOptions = { provider: 'openai', model: 'gpt-5', messages: [] }

async function* chunks(values: StreamChunk[]): AsyncGenerator<StreamChunk> {
  yield* values
}

async function collect(stream: AsyncIterable<StreamChunk>): Promise<StreamChunk[]> {
  const output: StreamChunk[] = []
  for await (const chunk of stream) output.push(chunk)
  return output
}

describe('splitThinkingText', () => {
  it('moves fragmented thinking tags into reasoning blocks and preserves replay alignment', async () => {
    const result = await collect(splitThinkingText(options, chunks([
      { type: 'block-start', index: 0, blockType: 'text' },
      { type: 'text-delta', index: 0, text: 'Answer <think' },
      { type: 'text-delta', index: 0, text: 'ing>private</think' },
      { type: 'text-delta', index: 0, text: 'ing> done' },
      { type: 'block-end', index: 0, block: { type: 'text', text: 'Answer <thinking>private</thinking> done' } },
      { type: 'usage', usage: { inputTokens: 1, outputTokens: 2 } },
      { type: 'finish', reason: { kind: 'stop' }, replayState: {
        response: { kind: 'pi-ai' },
        blocks: [{ type: 'text', textSignature: 'source-signature' }],
      } },
    ])))
    const blocks = result.filter(chunk => chunk.type === 'block-end')
    expect(blocks).toEqual([
      { type: 'block-end', index: 0, block: { type: 'text', text: 'Answer ' } },
      { type: 'block-end', index: 1, block: { type: 'reasoning', text: 'private' } },
      { type: 'block-end', index: 2, block: { type: 'text', text: ' done' } },
    ])
    expect(result.at(-1)).toMatchObject({ replayState: { blocks: [{ type: 'text' }, { type: 'reasoning' }, { type: 'text' }] } })
  })

  it('keeps a partial opening tag as literal text at stream completion', async () => {
    const result = await collect(splitThinkingText(options, chunks([
      { type: 'block-start', index: 0, blockType: 'text' },
      { type: 'text-delta', index: 0, text: 'literal <think' },
      { type: 'finish', reason: { kind: 'stop' } },
    ])))
    expect(result.filter(chunk => chunk.type === 'text-delta').map(chunk => chunk.text).join('')).toBe('literal <think')
  })

  it('flushes pending content before propagating a stream failure', async () => {
    const failure = new Error('stream failed')
    async function* broken(): AsyncGenerator<StreamChunk> {
      yield { type: 'block-start', index: 0, blockType: 'text' }
      yield { type: 'text-delta', index: 0, text: '<think' }
      throw failure
    }
    const observed: StreamChunk[] = []
    await expect(async () => {
      for await (const chunk of splitThinkingText(options, broken())) observed.push(chunk)
    }).rejects.toBe(failure)
    expect(observed.filter(chunk => chunk.type === 'text-delta').map(chunk => chunk.text).join('')).toBe('<think')
  })

  it('leaves non-GPT streams unchanged', async () => {
    const input: StreamChunk[] = [
      { type: 'block-start', index: 0, blockType: 'text' },
      { type: 'text-delta', index: 0, text: '<thinking>literal</thinking>' },
    ]
    await expect(collect(splitThinkingText({ ...options, model: 'claude-sonnet-4-6' }, chunks(input)))).resolves.toEqual(input)
  })
})
