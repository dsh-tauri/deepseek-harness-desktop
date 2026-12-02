import { HostedContent } from './hosted-content'

export interface HarnessContentProps {
  srcOverride?: string | null
  borderTint?: string | null
}

export function HarnessContent({ srcOverride = null, borderTint = null }: HarnessContentProps) {
  void srcOverride
  void borderTint
  return (
    <div className="relative flex min-h-0 flex-1" data-testid="dsh-harness-content">
      <HostedContent />
    </div>
  )
}
