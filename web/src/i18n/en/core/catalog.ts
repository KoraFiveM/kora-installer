import { register } from '../../index'

const messages = {
  'core.catalog.framework': 'Framework',
  'core.catalog.gameplay': 'Gameplay',
  'core.catalog.maps': 'Maps',
  'core.catalog.peds': 'Peds',
  'core.catalog.tools': 'Tools',
  'core.catalog.standalone': 'Standalone',
  'core.catalog.compatibility': 'Compatibility',
  'core.catalog.bridges': 'Bridges',
  'core.catalog.creators': 'Creators',
  'core.catalog.other': 'Other',
} as const

register('en', messages)
export default messages
