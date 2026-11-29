import type { CatalogResource, Group } from '@/api/types'
import { msg, type Msg } from '@/i18n'
import '@/i18n/en/core/catalog'

export const GROUP_ORDER: Group[] = ['framework', 'gameplay', 'standalone', 'maps', 'peds', 'compat', 'bridges', 'tools', 'creators', 'other']

export const GROUP_LABEL: Record<Group, Msg> = {
  framework: msg('core.catalog.framework'),
  gameplay: msg('core.catalog.gameplay'),
  standalone: msg('core.catalog.standalone'),
  maps: msg('core.catalog.maps'),
  peds: msg('core.catalog.peds'),
  compat: msg('core.catalog.compatibility'),
  bridges: msg('core.catalog.bridges'),
  tools: msg('core.catalog.tools'),
  creators: msg('core.catalog.creators'),
  other: msg('core.catalog.other'),
}

/** Ids (normalised: `_` and `-` are the same) of everything `ids` need, directly or not, not counting `ids` themselves. */
export function neededBy(list: CatalogResource[], ids: string[]): Set<string> {
  const norm = (s: string) => s.toLowerCase().replace(/_/g, '-')
  const byId = new Map(list.map((r) => [norm(r.id), r]))
  const out = new Set<string>()
  const queue = ids.map(norm)
  while (queue.length) {
    for (const d of byId.get(queue.pop()!)?.depends_on ?? []) {
      if (!out.has(norm(d))) {
        out.add(norm(d))
        queue.push(norm(d))
      }
    }
  }
  return out
}

/** A resource in the clash when adding `id` (with what it needs) to what is picked: it is, or conflicts with, something already picked or needed. */
export function conflictFor(list: CatalogResource[], picked: string[], id: string): CatalogResource | undefined {
  const norm = (s: string) => s.toLowerCase().replace(/_/g, '-')
  const have = new Set([...picked.map(norm), ...neededBy(list, picked)])
  const adding = new Set([norm(id), ...neededBy(list, [id])])
  const clash = (a: CatalogResource, b: Set<string>) => a.conflicts_with.some((c) => b.has(norm(c)))
  return list.find((r) => (have.has(norm(r.id)) && clash(r, adding)) || (adding.has(norm(r.id)) && clash(r, have)))
}

export function groupResources(list: CatalogResource[], query: string): [Group, CatalogResource[]][] {
  const q = query.trim().toLowerCase()
  const match = (r: CatalogResource) => !q || [r.id, r.title, r.description].some((t) => t?.toLowerCase().includes(q))
  const out: [Group, CatalogResource[]][] = []
  for (const g of GROUP_ORDER) {
    const items = list.filter((r) => r.group === g && r.kind !== 'internal' && match(r))
    if (items.length) out.push([g, items])
  }
  return out
}
