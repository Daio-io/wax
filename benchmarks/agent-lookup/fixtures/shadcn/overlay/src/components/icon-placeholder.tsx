import * as React from "react"
import * as Icons from "lucide-react"
import type { LucideProps } from "lucide-react"

// The shadcn CLI replaces IconPlaceholder with the chosen icon library at
// install time. This fixture keeps the upstream source and renders Lucide.
type IconPlaceholderProps = LucideProps & {
  lucide: string
  tabler?: string
  hugeicons?: string
  phosphor?: string
  remixicon?: string
}

export function IconPlaceholder({
  lucide,
  tabler: _tabler,
  hugeicons: _hugeicons,
  phosphor: _phosphor,
  remixicon: _remixicon,
  ...props
}: IconPlaceholderProps) {
  const Icon = (Icons as unknown as Record<string, React.ComponentType<LucideProps>>)[lucide]
  return Icon ? <Icon {...props} /> : null
}
