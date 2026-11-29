import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { Route, Routes } from 'react-router-dom'
import InstallWizard from '@/pages/InstallWizard'
import { AppShell } from './AppShell'
import { jsonResponse, renderApp } from '@/test/utils'

const fetchMock = vi.fn()
beforeEach(() => { fetchMock.mockReset(); vi.stubGlobal('fetch', fetchMock) })
afterEach(() => vi.unstubAllGlobals())

const gh = (ready: boolean) => ({ signed_in: ready, user: ready ? 'jay' : null, state: ready ? 'ready' : 'signed_out', missing_scopes: [], problem: null })
const keys = (n: number) => ({ keys: Array.from({ length: n }, (_, i) => ({ name: `k${i}`, last4: 'abcd', added: 0, servers: [], stopped_installs: 0 })), can_manage: true, path: null, keychain: { mode: 'auto', line: 'New keys go to the system keychain.', active: 'secret-service', available: true } })

const NO_ACCOUNT = { cfx_username: null, cfx_identifier: null, github_owner: null }
const ACCOUNT = { cfx_username: 'JSixty', cfx_identifier: 'fivem:4465268', github_owner: null }

function answer(github: boolean, saved: number, account = true) {
  let profile = account ? ACCOUNT : NO_ACCOUNT
  fetchMock.mockImplementation(async (url: string, init?: RequestInit) => {
    if (url === '/api/v1/github/status') return jsonResponse(200, gh(github))
    if (url === '/api/v1/keys') return jsonResponse(200, keys(saved))
    if (url === '/api/v1/profile') return jsonResponse(200, profile)
    if (url === '/api/v1/checks/cfx') {
      const name = JSON.parse(String(init?.body ?? '{}')).username
      if (name !== 'JSixty') return jsonResponse(200, { ok: false, id: null, username: null, identifier: null, message: `No Cfx.re account called "${name}" was found.` })
      profile = ACCOUNT // the panel remembers a found account
      return jsonResponse(200, { ok: true, id: 4465268, username: 'JSixty', identifier: 'fivem:4465268', message: 'Found JSixty.' })
    }
    if (url === '/api/v1/meta') return jsonResponse(200, { version: '1', node: 'n', platform: 'linux', remote: false, ops: [] })
    return jsonResponse(200, { alerts: [], servers: [] })
  })
}
const app = (route: string) => renderApp(<Routes><Route element={<AppShell />}><Route path="/install" element={<InstallWizard />} /><Route path="*" element={<p>page body</p>} /></Route></Routes>, route)

describe('Setup gate (the install wizard)', () => {
  it('shows the checklist instead of the wizard until a Cfx key and a Cfx.re account are saved and GitHub is signed in', async () => {
    answer(false, 0, false)
    app('/install')
    expect(await screen.findByRole('heading', { name: 'Get set up' })).toBeInTheDocument()
    expect(screen.getAllByText('Still to do')).toHaveLength(3)
  })

  it('waits for the Cfx.re account (the txAdmin admin) even with a key and GitHub, and checks and saves it right there', async () => {
    answer(true, 1, false)
    const user = userEvent.setup()
    app('/install')
    expect(await screen.findByRole('heading', { name: 'Get set up' })).toBeInTheDocument()
    expect(screen.getAllByText('Still to do')).toHaveLength(1)
    await user.type(screen.getByLabelText('Cfx.re username'), 'nobody')
    await user.click(screen.getByRole('button', { name: 'Check and save' }))
    expect(await screen.findByText('No Cfx.re account called "nobody" was found.')).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Get set up' })).toBeInTheDocument()
    await user.clear(screen.getByLabelText('Cfx.re username'))
    await user.type(screen.getByLabelText('Cfx.re username'), 'JSixty{Enter}')
    // Found and remembered: the checklist is done, so the wizard takes its place.
    await waitFor(() => expect(screen.queryByRole('heading', { name: 'Get set up' })).toBeNull())
  })

  it('names only what is still missing', async () => {
    answer(true, 0)
    app('/install')
    expect(await screen.findByRole('heading', { name: 'Get set up' })).toBeInTheDocument()
    expect(screen.getAllByText('Done')).toHaveLength(2)
    expect(screen.getAllByText('Still to do')).toHaveLength(1)
    expect(screen.queryByLabelText('Cfx.re username')).toBeNull()
  })

  it('leaves every other page open, so servers can still be added and managed', async () => {
    answer(false, 0)
    app('/')
    expect(await screen.findByText('page body')).toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: 'Get set up' })).toBeNull()
  })

  it('does not show the checklist once all three are done', async () => {
    answer(true, 1)
    app('/install')
    await waitFor(() => expect(fetchMock.mock.calls.some(([u]) => u === '/api/v1/keys')).toBe(true))
    await waitFor(() => expect(fetchMock.mock.calls.some(([u]) => u === '/api/v1/github/status')).toBe(true))
    await new Promise((r) => setTimeout(r, 200))
    expect(screen.queryByRole('heading', { name: 'Get set up' })).toBeNull()
  })

  it('never blocks when the answers cannot be read', async () => {
    fetchMock.mockImplementation(async (url: string) => (url.endsWith('/github/status') || url.endsWith('/keys') || url.endsWith('/profile') ? jsonResponse(500, { message: 'x' }) : url.endsWith('/meta') ? jsonResponse(200, { version: '1', node: 'n', platform: 'linux', remote: false, ops: [] }) : jsonResponse(200, { alerts: [] })))
    app('/install')
    await new Promise((r) => setTimeout(r, 300))
    expect(screen.queryByRole('heading', { name: 'Get set up' })).toBeNull()
  })
})
