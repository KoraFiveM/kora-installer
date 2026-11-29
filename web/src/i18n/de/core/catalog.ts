import { register } from '../../index'
import type en from '../../en/core/catalog'

// German (beta): machine-assisted, to be checked by a native speaker before release.
const messages = {
  'core.catalog.framework': 'Grundlage',
  'core.catalog.gameplay': 'Spielinhalte',
  'core.catalog.maps': 'Karten',
  'core.catalog.peds': 'Spielfiguren',
  'core.catalog.tools': 'Werkzeuge',
  'core.catalog.standalone': 'Eigenständig',
  'core.catalog.compatibility': 'Kompatibilität',
  'core.catalog.bridges': 'Brücken',
  'core.catalog.creators': 'Creator',
  'core.catalog.other': 'Sonstiges',
} satisfies Record<keyof typeof en, string>

register('de', messages)
