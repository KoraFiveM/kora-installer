import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { cleanup, render, screen, waitFor, within } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import userEvent from '@testing-library/user-event'
import InstallWizard from './InstallWizard'
import { installMock } from '@/api/mock'
import { api } from '@/api/client'
import type { InstallRequest, Meta } from '@/api/types'
import { AlertsProvider } from '@/lib/app'
import { renderApp, rememberCfxAccount } from '@/test/utils'
import { ToolchainActions } from '@/components/ToolchainActions'

// These tests are about the steps, not the setup checklist (SetupGate.test.tsx): treat Cfx and GitHub as set up.
vi.mock('@/pages/install/setup', () => ({ useSetup: () => ({ cfxReady: true, githubReady: true, blocked: false, settled: true }) }))

beforeAll(() => {
  history.replaceState(null, '', '/')
  installMock() // the wizard runs against the built-in mock backend
})

/** Render the wizard with the `/meta` answer already known, as it is under the app shell. */
function renderWithMeta(meta: Partial<Meta>) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: 0 } } })
  qc.setQueryData(['meta'], { version: '0', api: 1, platform: 'linux', ops: [], node: 'n', ...meta })
  return render(
    <QueryClientProvider client={qc}>
      <AlertsProvider>
        <MemoryRouter initialEntries={['/install']}><InstallWizard /></MemoryRouter>
      </AlertsProvider>
    </QueryClientProvider>,
  )
}

const KEY = 'cfxk_abcdefghij_12345'
const heading = (name: string, opts?: { timeout: number }) => screen.findByRole('heading', { name }, opts)
const next = (user: ReturnType<typeof userEvent.setup>) => user.click(screen.getByRole('button', { name: 'Next' }))
const installButton = () => screen.getByRole('button', { name: 'Install the server' })

/** What an install with every suggested answer left alone must send. */
async function defaultBody(): Promise<InstallRequest> {
  const d = await api.installs.defaults()
  return {
    source: 'clone', versions: 'released', name: d.name, dir: d.dir, hostname: d.hostname, license_key: KEY, ports: d.ports, txadmin_public: false,
    artifact_url: null, game_build: null, resources: 'all', db: 'install_if_missing', service: true, firewall: true, github_owner: null,
    dry_run: false, db_admin: null, start: true, cfx_identifier: 'fivem:4465268',
    // A pasted key is saved by default (under "Main" when nothing is saved yet).
    save_license_key_as: 'Main',
  }
}

/** Catch what the wizard sends without really starting an install (the answer never arrives). */
function catchStart() {
  return vi.spyOn(api.installs, 'start').mockImplementation(() => new Promise(() => {}))
}

/** Licence key, name, and on to the last screen: the short path. */
async function quickToReview(user: ReturnType<typeof userEvent.setup>) {
  await user.type(await screen.findByLabelText('Licence key'), KEY)
  await next(user)
  await screen.findByLabelText('Server name')
  await next(user)
  await heading('Check and install')
}

beforeEach(async () => {
  installMock() // fresh fake data for every test
  await rememberCfxAccount() // the setup checklist makes sure of it before the wizard opens
})
afterEach(() => vi.restoreAllMocks())

describe('Install wizard: the short path', () => {
  it('installs with only the licence key typed, and sends the suggested answers', async () => {
    const user = userEvent.setup()
    const start = catchStart()
    const want = await defaultBody()
    renderApp(<InstallWizard />, '/install')

    // 1. Licence key: numbered steps and a link to the portal. It is the only thing that must be typed.
    const key = await screen.findByLabelText('Licence key')
    expect(await heading('Your licence key')).toBeInTheDocument()
    expect(within(screen.getByRole('list', { name: 'Steps' })).getAllByRole('listitem').map((li) => li.textContent)).toEqual(['1. Your licence key', '2. Name your server', '3. Check and install'])
    const portal = screen.getByRole('link', { name: /Open the Cfx\.re portal/ })
    expect(portal).toHaveAttribute('href', 'https://portal.cfx.re/servers/registration-keys')
    expect(portal).toHaveAttribute('target', '_blank')
    expect(portal).toHaveAttribute('rel', 'noreferrer')
    expect(screen.getAllByRole('listitem').map((li) => li.textContent)).toEqual(expect.arrayContaining([
      'Open the Cfx.re portal and sign in.',
      'Choose "Server keys", then register a new key.',
      'Copy the key and paste it below.',
    ]))
    expect(key).toHaveAttribute('type', 'password')
    expect(screen.getByRole('button', { name: 'Next' })).toBeDisabled()
    expect(screen.getByText('Paste your licence key. It is a long string of letters and numbers.')).toBeInTheDocument()
    await user.type(key, KEY)
    await user.click(screen.getByRole('button', { name: 'Show the licence key' }))
    expect(key).toHaveAttribute('type', 'text')
    await next(user)

    // 2. Name: already filled in. The folder follows from it and is shown as plain text.
    expect(await heading('Name your server')).toBeInTheDocument()
    expect(screen.getByLabelText('Server name')).toHaveValue(want.name)
    expect(screen.getByText(want.dir)).toBeInTheDocument()
    expect(screen.queryByLabelText('Server folder')).not.toBeInTheDocument()
    expect(screen.getByText(/plain copies of the originals, at released versions/)).toBeInTheDocument()
    await next(user)

    // 3. Check and install: every suggested answer, in plain words, each with Change.
    expect(await heading('Check and install')).toBeInTheDocument()
    for (const text of [/Provided \(hidden\)/, "Kora's resources as they are (plain copies)", 'Released versions (stable)', want.name, want.dir, `Game ${want.ports.game}, txAdmin ${want.ports.txadmin}`, 'Recommended', 'Everything', 'Set up for me', 'Automatic', 'Open the game port', 'Yes', 'JSixty (fivem:4465268). Remembered from your last install.']) {
      expect(screen.getByText(text)).toBeInTheDocument()
    }
    for (const row of ['Licence key', 'Resources come from', 'Versions', 'Name', 'Folder', 'Ports', 'FiveM server build', 'Resources', 'Database', 'Firewall', 'Background service', 'Sign in to txAdmin with your Cfx.re account']) {
      expect(screen.getByRole('button', { name: `Change ${row}` })).toBeInTheDocument()
    }
    expect(screen.queryByText(/cfxk_abcdefghij/)).not.toBeInTheDocument()
    expect(await screen.findByText(/Disk space/)).toBeInTheDocument()
    expect(await screen.findByText(/need administrator rights/)).toBeInTheDocument()
    await waitFor(() => expect(installButton()).toBeEnabled(), { timeout: 3000 })
    await user.click(installButton())
    expect(start).toHaveBeenCalledTimes(1)
    expect(start.mock.calls[0][0]).toEqual(want)
  })

  it('"Change" on a line opens that step and comes back to the last screen', async () => {
    const user = userEvent.setup()
    const start = catchStart()
    const want = await defaultBody()
    renderApp(<InstallWizard />, '/install')
    await quickToReview(user)

    await user.click(screen.getByRole('button', { name: 'Change Database' }))
    expect(await heading('Database')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Install the server' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Next' })).not.toBeInTheDocument()
    await user.click(screen.getByLabelText(/Skip the database/))
    await user.click(screen.getByRole('button', { name: 'Back to the summary' }))
    expect(await heading('Check and install')).toBeInTheDocument()
    expect(screen.getByText('Skip')).toBeInTheDocument()
    expect(screen.getByText('Not needed')).toBeInTheDocument()

    // the Cfx.re account (remembered from the setup checklist) is one click away, and can be checked again
    await user.click(screen.getByRole('button', { name: 'Change Sign in to txAdmin with your Cfx.re account' }))
    await user.clear(await screen.findByLabelText('Cfx.re username'))
    await user.type(screen.getByLabelText('Cfx.re username'), 'JSixty')
    await user.click(screen.getByRole('button', { name: 'Check' }))
    await screen.findByText(/Found JSixty/)
    await user.click(screen.getByRole('button', { name: 'Back to the summary' }))
    expect(await screen.findByText('JSixty (fivem:4465268)')).toBeInTheDocument()

    // the folder line opens the name step with the folder box showing
    await user.click(screen.getByRole('button', { name: 'Change Folder' }))
    expect(await screen.findByLabelText('Server folder')).toHaveValue(want.dir)
    await user.click(screen.getByRole('button', { name: 'Back to the summary' }))

    await waitFor(() => expect(installButton()).toBeEnabled(), { timeout: 3000 })
    await user.click(installButton())
    expect(start.mock.calls[0][0]).toEqual({ ...want, db: 'skip', cfx_identifier: 'fivem:4465268' })
  })

  it('shows a port that is already in use on the last screen, as an alert beside its line', async () => {
    const user = userEvent.setup()
    const d = await api.installs.defaults()
    const free = d.ports.game + 7
    vi.spyOn(api.installs, 'checkPorts').mockImplementation(async (p) => ({
      game: p.game === d.ports.game
        ? { port: p.game, ok: false, text: `${p.game} is already in use. ${free} is free.`, suggestion: free }
        : { port: p.game, ok: true, text: `${p.game} is free`, suggestion: null },
      txadmin: { port: p.txadmin, ok: true, text: `${p.txadmin} is free`, suggestion: null },
    }))
    renderApp(<InstallWizard />, '/install')
    await quickToReview(user)

    const problem = await screen.findByText('One of the ports is already in use. Pick a free one.')
    expect(problem).toHaveAttribute('role', 'alert')
    const why = screen.getByText('The server cannot be installed yet. Fix the problem marked in red above.')
    expect(why).toHaveAttribute('role', 'alert')
    expect(why).not.toHaveClass('text-muted-foreground')
    expect(installButton()).toBeDisabled()

    // fix it from the same line
    await user.click(screen.getByRole('button', { name: 'Change Ports' }))
    await user.click(await screen.findByRole('button', { name: `Use ${free}` }))
    await user.click(screen.getByRole('button', { name: 'Back to the summary' }))
    expect(await screen.findByText(`Game ${free}, txAdmin ${d.ports.txadmin}`)).toBeInTheDocument()
    await waitFor(() => expect(installButton()).toBeEnabled(), { timeout: 3000 })
    expect(screen.queryByText(/cannot be installed yet/)).not.toBeInTheDocument()
    expect(screen.queryByText('One of the ports is already in use. Pick a free one.')).not.toBeInTheDocument()
  })

  it('says so on the last screen when an answer changed there is left unfinished', async () => {
    const user = userEvent.setup()
    renderApp(<InstallWizard />, '/install')
    await quickToReview(user)
    await user.click(screen.getByRole('button', { name: 'Change Resources' }))
    await user.click(await screen.findByLabelText(/Let me pick/))
    await user.click(screen.getByRole('button', { name: 'Back to the summary' }))
    expect(await screen.findByText('Pick at least one resource, or choose to install everything.')).toHaveAttribute('role', 'alert')
    expect(installButton()).toBeDisabled()
  })

  it('a development server adds the GitHub step, and Next says why it waits', async () => {
    const user = userEvent.setup()
    renderApp(<InstallWizard />, '/install')
    await user.type(await screen.findByLabelText('Licence key'), KEY)
    await next(user)
    await user.click(await screen.findByRole('button', { name: 'Choose where they come from' }))
    expect(screen.getByLabelText(/Kora's resources as they are/)).toBeChecked()
    expect(screen.getByLabelText(/Released versions/)).toBeChecked()
    await user.click(screen.getByLabelText(/Make my own copies on GitHub/))
    // Choosing your own copies moves the versions to the usual answer for them, until the person picks versions.
    expect(screen.getByLabelText(/Latest changes/)).toBeChecked()
    expect(screen.getByText('3. GitHub')).toBeInTheDocument()
    expect(screen.getByText('4. Check and install')).toBeInTheDocument()
    await next(user)
    expect(await heading('GitHub')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Next' })).toBeDisabled()
    expect(screen.getByText('Sign in to GitHub to continue.')).toBeInTheDocument()
  })

  it('"Continue where I left off" brings the saved answers to the last screen as they are', async () => {
    const user = userEvent.setup()
    const start = catchStart()
    const d = await api.installs.defaults()
    vi.spyOn(api.installs, 'defaults').mockResolvedValue({
      ...d,
      saved: { mode: 'production', source: 'clone', versions: 'released', name: 'old-one', dir: '/srv/games/old-one', hostname: 'Old One', ports: { game: 30555, txadmin: 40555 }, db: 'skip', resources: { only: ['kora_core', 'chat'] }, service: false, firewall: false, cfx_identifier: 'fivem:99', txadmin_public: false, artifact_url: null, game_build: null, github_owner: null, start: false, license_key_name: null },
    })
    renderApp(<InstallWizard />, '/install')
    await user.click(await screen.findByRole('button', { name: 'Continue where I left off' }))
    // the licence key is never kept, so it is asked again
    await user.type(await screen.findByLabelText('Licence key'), KEY)
    await next(user)
    expect(await screen.findByLabelText('Server name')).toHaveValue('old-one')
    expect(screen.getByLabelText('Server folder')).toHaveValue('/srv/games/old-one')
    await next(user)
    expect(await heading('Check and install')).toBeInTheDocument()
    for (const text of ['old-one', '/srv/games/old-one', 'Old One', 'Game 30555, txAdmin 40555', '2 picked, plus what they need', 'Skip', 'Leave closed', 'No', 'fivem:99. Remembered from your last install.']) {
      expect(screen.getByText(text)).toBeInTheDocument()
    }
    await waitFor(() => expect(installButton()).toBeEnabled(), { timeout: 3000 })
    await user.click(installButton())
    expect(start.mock.calls[0][0]).toMatchObject({ name: 'old-one', dir: '/srv/games/old-one', hostname: 'Old One', ports: { game: 30555, txadmin: 40555 }, db: 'skip', resources: { only: ['kora_core', 'chat'] }, service: false, firewall: false, cfx_identifier: 'fivem:99', license_key: KEY })
  })
})

describe('Install wizard: every step', () => {
  it('"Choose everything myself" walks every step, and untouched answers send the same as the short path', async () => {
    const user = userEvent.setup()
    const start = catchStart()
    const want = await defaultBody()
    renderApp(<InstallWizard />, '/install')
    await screen.findByLabelText('Licence key')
    await user.click(screen.getByRole('button', { name: 'Choose everything myself' }))

    const seen: string[] = []
    const see = async (title: string) => { seen.push((await heading(title)).textContent ?? '') }
    await see('Where the resources come from')
    expect(screen.getByLabelText(/Kora's resources as they are/)).toBeChecked()
    await next(user)
    await see('Which versions')
    expect(screen.getByLabelText(/Released versions/)).toBeChecked()
    await next(user)
    await see('Name your server')
    expect(screen.getByLabelText('Server folder')).toHaveValue(want.dir)
    await next(user)
    await see('Ports')
    expect(await screen.findAllByText(/is free/, undefined, { timeout: 3000 })).toHaveLength(2)
    await next(user)
    await see('FiveM server build')
    await next(user)
    await see('Resources')
    await next(user)
    // Database: "set it up for me" is first and already chosen, so a clean machine works
    await see('Database')
    const dbChoices = await screen.findAllByRole('radio', { name: /database/i })
    expect(dbChoices[0]).toHaveAccessibleName(/Set up the database for me \(recommended\)/)
    expect(dbChoices[0]).toBeChecked()
    expect(screen.getByLabelText(/Use the database already on this computer/)).not.toBeChecked()
    await next(user)
    await see('Options')
    await next(user)
    await see('Your licence key')
    expect(screen.getByRole('button', { name: 'Next' })).toBeDisabled()
    await user.type(screen.getByLabelText('Licence key'), KEY)
    await next(user)
    // Cfx.re account: empty means skip
    await see('Your Cfx.re account')
    await next(user)
    await see('Check and install')
    expect(seen).toHaveLength(11)
    expect(within(screen.getByRole('list', { name: 'Steps' })).getAllByRole('listitem')).toHaveLength(11)
    await waitFor(() => expect(installButton()).toBeEnabled(), { timeout: 3000 })
    await user.click(installButton())
    expect(start.mock.calls[0][0]).toEqual(want)
  })

  it('keeps the folder following the name, and can go back to the short setup', async () => {
    const user = userEvent.setup()
    renderApp(<InstallWizard />, '/install')
    await screen.findByLabelText('Licence key')
    await user.click(screen.getByRole('button', { name: 'Choose everything myself' }))
    await screen.findByLabelText(/Kora's resources as they are/)
    await next(user)
    await next(user)
    const name = await screen.findByLabelText('Server name')
    await user.clear(name)
    await user.type(name, 'Friday Night RP')
    expect(screen.getByLabelText('Server folder')).toHaveValue('/srv/fivem/friday-night-rp')
    await user.click(screen.getByRole('button', { name: 'Use the short setup' }))
    // answers are kept
    await quickToReview(user)
    expect(screen.getByText('friday-night-rp')).toBeInTheDocument()
    expect(screen.getByText('/srv/fivem/friday-night-rp')).toBeInTheDocument()
  })
})

describe('Install wizard: who may install', () => {
  it('lets a remote token admin install while the destructive actions are off', async () => {
    renderWithMeta({ remote: true, allow_remote_destructive: false, identity: { name: 'sam', provider: 'token', role: 'admin' } })
    expect(await screen.findByLabelText('Licence key')).toBeInTheDocument()
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  })

  it('offers "Add an existing server" on the first step, so the wizard is never a dead end', async () => {
    renderWithMeta({ remote: false, identity: { name: 'sam', provider: 'local', role: 'admin' } })
    expect(await screen.findByRole('link', { name: 'Add an existing server' })).toHaveAttribute('href', '/?add=1')
  })

  it('lets a Tailscale admin install', async () => {
    renderWithMeta({ remote: true, allow_remote_destructive: true, identity: { name: 'sam', provider: 'tailscale', role: 'admin' } })
    expect(await screen.findByLabelText('Licence key')).toBeInTheDocument()
  })

  it('still stops a remote operator from installing, with the reason', async () => {
    renderWithMeta({ remote: true, identity: { name: 'kim', provider: 'tailscale', role: 'operator' } })
    expect(await screen.findByRole('alert')).toHaveTextContent('Your account (operator) cannot do this. Ask an administrator for admin access.')
    expect(screen.queryByLabelText('Licence key')).not.toBeInTheDocument()
  })

  it('tells someone who is not an administrator why, instead of showing the steps', async () => {
    renderWithMeta({ remote: false, identity: { name: 'kim', provider: 'local', role: 'operator' } })
    expect(await screen.findByRole('alert')).toHaveTextContent('Your account (operator) cannot do this. Ask an administrator for admin access.')
    expect(screen.queryByRole('button', { name: 'Next' })).not.toBeInTheDocument()
  })
})

describe('Install wizard: when a step fails', () => {
  /** Short path to the summary with this server name, then install. */
  async function installNamed(user: ReturnType<typeof userEvent.setup>, name: string, fixes = false) {
    installMock({ scenario: 'default', speed: 0 })
    await rememberCfxAccount()
    renderApp(fixes ? <ToolchainActions><InstallWizard /></ToolchainActions> : <InstallWizard />, '/install')
    await user.type(await screen.findByLabelText('Licence key'), KEY)
    await next(user)
    const box = await screen.findByLabelText('Server name')
    await user.clear(box)
    await user.type(box, name)
    await next(user)
    await heading('Check and install')
    await waitFor(() => expect(installButton()).toBeEnabled(), { timeout: 3000 })
    await user.click(installButton())
    return heading('The install stopped')
  }

  it('says what happened and retries only that step, without asking for anything again', async () => {
    const user = userEvent.setup()
    const resume = vi.spyOn(api.installs, 'resume')
    await installNamed(user, 'fail-town')
    const alert = screen.getByRole('alert')
    expect(alert).toHaveTextContent("Could not log in to the database server as 'root'")
    // The technical part is folded away; the fixes are buttons. The database step cannot be skipped.
    expect(screen.getByText('Show details')).toBeInTheDocument()
    expect(within(alert).getByRole('button', { name: 'Change the database choice' })).toBeInTheDocument()
    expect(within(alert).queryByRole('button', { name: 'Skip this step' })).toBeNull()
    expect(screen.getByText(/What was kept/)).toBeInTheDocument()
    await user.click(within(alert).getByRole('button', { name: 'Try this step again' }))
    expect(await heading('All done')).toBeInTheDocument()
    expect(resume).toHaveBeenCalledTimes(1)
    expect(resume.mock.calls[0][1]).toBeUndefined() // no step skipped
    // The finished page says the same things as the server's Overview page (note about the address, folder button), and has no "Stop server".
    expect(screen.getByText(/address on your own network/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Copy path|Open folder/ })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Stop server' })).not.toBeInTheDocument()
  })

  it('offers to skip a step that is safe to skip, and finishes without it', async () => {
    const user = userEvent.setup()
    await installNamed(user, 'skip-town')
    const alert = screen.getByRole('alert')
    expect(alert).toHaveTextContent('it did not start')
    await user.click(within(alert).getByRole('button', { name: 'Skip this step' }))
    expect(await heading('All done')).toBeInTheDocument()
    expect(screen.getByText('Skipped: you chose to go on without it')).toBeInTheDocument()
  })

  it('"Change the database choice" opens that page with the answers kept', async () => {
    const user = userEvent.setup()
    await installNamed(user, 'fail-town')
    await user.click(within(screen.getByRole('alert')).getByRole('button', { name: 'Change the database choice' }))
    expect(await heading('Database')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Back to the summary' }))
    expect(await heading('Check and install')).toBeInTheDocument()
    expect(screen.getByText(/Provided \(hidden\)/)).toBeInTheDocument()
  })

  it('shows the GitHub sign-in when the step needs it', async () => {
    const user = userEvent.setup()
    await installNamed(user, 'github-town')
    await user.click(within(screen.getByRole('alert')).getByRole('button', { name: 'Sign in to GitHub' }))
    expect(await screen.findByText(/Kora tries the step again by itself/)).toBeInTheDocument()
    expect(screen.getAllByRole('button', { name: 'Sign in to GitHub' }).length).toBeGreaterThan(0)
  })

  it('retries the failed step by itself once the GitHub sign-in worked, and says so', async () => {
    const user = userEvent.setup()
    const resume = vi.spyOn(api.installs, 'resume')
    await installNamed(user, 'github-town')
    await user.click(within(screen.getByRole('alert')).getByRole('button', { name: 'Sign in to GitHub' }))
    const panel = (await screen.findByText(/Kora tries the step again by itself/)).closest('[role="alert"], [role="status"], div')!.parentElement as HTMLElement
    await user.click(within(panel).getByRole('button', { name: 'Sign in to GitHub' }))
    expect(await heading('All done', { timeout: 8000 })).toBeInTheDocument()
    expect(resume).toHaveBeenCalledTimes(1)
  })

  it('"Install it for me" on a failed step installs the tool, then retries that step without another click', async () => {
    const user = userEvent.setup()
    const resume = vi.spyOn(api.installs, 'resume')
    await installNamed(user, 'nogh-town', true)
    const alert = screen.getByRole('alert')
    expect(alert).toHaveTextContent('GitHub CLI')
    await user.click(within(alert).getByRole('button', { name: 'Install the GitHub CLI for me' }))
    expect(await heading('All done', { timeout: 8000 })).toBeInTheDocument()
    expect(resume).toHaveBeenCalledTimes(1)
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('"Start it for me" on a stopped database starts it, then retries that step without another click', async () => {
    const user = userEvent.setup()
    const resume = vi.spyOn(api.installs, 'resume')
    await installNamed(user, 'nodb-town', true)
    await user.click(within(screen.getByRole('alert')).getByRole('button', { name: 'Start it for me' }))
    expect(await heading('All done', { timeout: 8000 })).toBeInTheDocument()
    expect(resume).toHaveBeenCalledTimes(1)
  })
})

describe('Install wizard: an install that stopped', () => {
  it('shows ONE banner for it (not "continue" and "carry on" for the same install), with both ways forward', async () => {
    const user = userEvent.setup()
    installMock({ scenario: 'default', speed: 0 })
    await rememberCfxAccount()
    renderApp(<InstallWizard />, '/install')
    await user.type(await screen.findByLabelText('Licence key'), KEY)
    await next(user)
    const box = await screen.findByLabelText('Server name')
    await user.clear(box)
    await user.type(box, 'fail-twice')
    await next(user)
    await waitFor(() => expect(installButton()).toBeEnabled(), { timeout: 3000 })
    await user.click(installButton())
    await screen.findByRole('heading', { name: 'The install stopped' })
    cleanup()
    renderApp(<InstallWizard />, '/install')
    expect(await screen.findByText(/An install stopped and can carry on/)).toBeInTheDocument()
    expect(screen.queryByText('Continue where you left off?')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Carry on' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Change my answers first' })).toBeInTheDocument()
  })
})

describe('Install wizard: Browse for the server folder', () => {
  it('the local panel opens a folder window and puts the chosen folder in the box', async () => {
    const user = userEvent.setup()
    const pick = vi.spyOn(api, 'pickFolder').mockResolvedValue('D:\\Servers\\friday')
    renderApp(<InstallWizard />, '/install')
    await user.type(await screen.findByLabelText('Licence key'), KEY)
    await next(user)
    await user.click(await screen.findByRole('button', { name: 'Use another folder' }))
    await user.click(await screen.findByRole('button', { name: 'Browse...' }))
    expect(pick).toHaveBeenCalledWith('Choose the server folder')
    await waitFor(() => expect(screen.getByLabelText('Server folder')).toHaveValue('D:\\Servers\\friday'))
    // closing the window without choosing keeps what was there
    pick.mockResolvedValue(null)
    await user.click(screen.getByRole('button', { name: 'Browse...' }))
    expect(screen.getByLabelText('Server folder')).toHaveValue('D:\\Servers\\friday')
  })
})
