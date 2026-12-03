## Kora Installer v0.9.10

Legacy resources keep their manifests: nothing is patched, and no write grants are needed.

### Changed
- **No more manifest patching.** Resources written for ox_lib, qb-core, PolyZone, oxmysql or mysql-async now run with their manifests exactly as they are. FXServer finds `@ox_lib/init.lua` and `@PolyZone/...` in kora_lib, `@qb-core/...` in kora_core, and `@oxmysql/lib/MySQL.lua` and `@mysql-async/lib/MySQL.lua` in kora_sql, because those resources stand in for the old names. Nothing has to be granted, and a resource you copy in works on its first start.
- **Kora tidies up after the old patcher.** When you update a server whose kora_lib no longer patches manifests, Kora removes the `exec resources/[kora]/kora_lib/grants.cfg` line from `server.cfg` (leaving a one-line note), deletes `grants.cfg`, and puts back the original manifest of each resource the patcher changed. A manifest you edited after it was patched is left alone, and the update report names it so you can compare it with its `.kora-orig` backup.
- New servers no longer get the `grants.cfg` line in `server.cfg`.

### Install and update
Run `kora self-update`, then `kora panel restart` to load the new version of the background panel. Then update your servers: they get the new kora_lib, kora_core and kora_sql, and the tidy-up runs at the same time.

## Kora Installer v0.9.9

Legacy resources that use oxmysql, mysql-async or ox_lib work without placeholder resources or hand-written grants.

### Changed
- **No more oxmysql and mysql-async placeholders.** New servers no longer get `[compat]/oxmysql` and `[compat]/mysql-async`. kora_lib now rewrites a resource's `@oxmysql/lib/MySQL.lua` and `@mysql-async/lib/MySQL.lua` includes and its `dependency 'oxmysql'` / `'mysql-async'` lines to kora_sql, and ox_inventory's oxmysql version check passes while kora_sql runs. Servers that already have the placeholders keep them (updates list them as no longer in the catalog). They are harmless, and you can delete them.

### Added
- **Legacy manifests are patched without hand-written grants.** kora_lib keeps the `add_filesystem_permission` lines it needs in a file it generates in its own folder (`grants.cfg`). After every update and whenever you add resources, Kora adds the `exec resources/[kora]/kora_lib/grants.cfg` line to `server.cfg` if it is missing, and grants every resource kora_lib will patch, so they are patched on their next start. A resource you copy in by hand is patched after one server restart, and the console says so.

### Install and update
Run `kora self-update`, then `kora panel restart` to load the new version of the background panel. Update your servers to get the new kora_lib and the `server.cfg` line.

## Kora Installer v0.9.8

Updates that restart the server work when the panel runs as your own account.

### Fixed
- **Updates that restart the server no longer roll back on Linux.** When an update needed a full restart, Kora asked systemd directly to restart the server's background service. The panel runs as your own account, so systemd refused ("Interactive authentication required") and every updated resource was rolled back. The restart now goes through Kora's administrator service, the same way the panel's Start, Stop and Restart buttons do.
- **No more "On a single commit" badges after switching to the latest changes.** A resource still on the release Kora installed counts as on its normal version until the next update moves it onto its branch. A commit you checked out yourself still shows the badge.

### Install and update
Run `kora self-update`, then `kora panel restart` to load the new version of the background panel. Your servers keep working.

## Kora Installer v0.9.7

New servers follow the latest changes, and switching an existing server to them works.

### Changed
- **New installs follow the latest changes by default.** Every resource is installed from the newest commit of its main branch instead of the last release, so you get fixes as soon as they land. This applies to plain clones too (before, only your own copies did). Released versions are still there: pick them in the install wizard, pass `--versions released` to `kora install`, or change it later under the server's **Which versions** setting. A server installed with a background service also gets the daily 04:00 automatic update, as servers following the latest changes always have. Existing servers keep their setting.

### Fixed
- **"Which versions: latest" no longer marks every resource "Needs attention".** On a server installed with released versions and without your own GitHub copies, switching to the latest changes and checking for updates failed for every resource with "'upstream' does not appear to be a git repository". Kora now sets up what it needs by itself on the next check, then shows the new commits as normal updates. Updating puts each resource back on its branch (`main`), so your own commits land there. A resource you put on another branch yourself is still left alone.

### Install and update
Run `kora self-update`, or use the install lines from the 0.8.0 notes below (MSI, `install.ps1`, .deb or `install.sh`). Your servers keep working. `kora panel restart` loads the new version of the background panel. Then press **Check** on the Updates page again.

## Kora Installer v0.9.6

The txAdmin recipe is the single source of the resource list and the server files.

### Changed
- **`server.cfg`, `permissions.cfg` and the database come from the txAdmin recipe.** The installer downloads `recipe.yaml`, `server.cfg`, `permissions.cfg` and `kora.sql` from KoraFiveM/txAdminRecipe at the commit it is pinned to, fills in the txAdmin placeholders, and keeps the licence key and database login in `secrets.cfg` (readable only by you). Optional resources are switched on by uncommenting their lines, the same way you would in txAdmin. If GitHub cannot be reached, the copy built into the installer is used and the install says so.
- **No `ox_lib`, `qb-core` or `PolyZone` resources are installed.** kora_lib provides them and rewrites the `@ox_lib`, `@qb-core` and `@PolyZone` includes of other resources when the server starts. A script that uses ox_lib needs `add_filesystem_permission kora_lib write <resource>` in `server.cfg`; kora_lib logs the exact line when it is missing. Remove any old `ox_lib`, `qb-core` or `PolyZone` folder from your server.
- **The server name is no longer written to `server.cfg`.** Set it in the Cfx Portal (portal.cfx.re). The installer's hostname field and `--hostname` have no effect on `server.cfg`.
- **`mapmanager` is no longer started.** The recipe does not install the cfx default resources and no Kora resource needs it.

### Install and update
Run `kora self-update`, or use the install lines from the 0.8.0 notes below (MSI, `install.ps1`, .deb or `install.sh`). Existing servers keep their current `server.cfg`; the changes above apply to new installs. `kora panel restart` loads the new version of the background panel.

## Kora Installer v0.9.5

The resources page follows the server's resources folder.

### Fixed
- **A resource whose folder you removed no longer shows as installed.** The page listed every resource remembered from the install, so a deleted folder (for example `[cfx-default]`) stayed on the list. It now lists the resources whose folder is still in `resources/`, and looks again every few seconds. Kora still remembers the install: put the folder back and the row returns. `server.cfg` is not changed, so remove the `ensure` line of a folder you deleted yourself.

### Install and update
Run `kora self-update`, or use the install lines from the 0.8.0 notes below (MSI, `install.ps1`, .deb or `install.sh`). Your servers keep working. `kora panel restart` loads the new version of the background panel.

## Kora Installer v0.9.4

Updating Kora on Linux now restarts what runs it.

### Fixed
- **Linux: after `kora self-update`, Kora's administrator service and Kora Panel run the new version.** Before, they kept the old program until the next reboot. After updating to 0.9.3, starting a server's background service then still failed with "Interactive authentication required". The update now restarts the administrator service a few seconds later. With `sudo kora self-update`, your panel restarts too. After the panel's own Update button, press "Restart now" as before.

### Install and update
Run `kora self-update`, or use the install lines from the 0.8.0 notes below (MSI, `install.ps1`, .deb or `install.sh`). Your servers keep working. **Updating from 0.9.3 or older on Linux:** the program doing this update is still the old one, so this time restart by hand afterwards: `sudo systemctl restart kora.service`, then `kora panel restart`. Later updates do it themselves.

## Kora Installer v0.9.3

The server's background service starts from Kora Panel on Linux.

### Fixed
- **Linux: the background service now starts after an install from Kora Panel.** The install said "Your server is installed", then `Could not start the background service: ... Interactive authentication required`. The panel's Start, Stop and Restart buttons failed the same way. Only root may start a system service on Linux, and the panel asked as you. Kora's administrator service now starts, stops and restarts a server's service for the account it was made for, and refuses everyone else. After updating, press Start.

### Install and update
Run `kora self-update`, or use the install lines from the 0.8.0 notes below (MSI, `install.ps1`, .deb or `install.sh`). The administrator service is updated with Kora. Your servers keep working. `kora panel restart` loads the new version of the background panel.

## Kora Installer v0.9.2

Installing a server with its background service from Kora Panel works on Linux again.

### Fixed
- **Linux: "Register the background service" no longer fails** with `icacls.exe ... (No such file or directory)` when installing from Kora Panel. After registering the service, Kora ran a Windows-only step on every system. It now runs on Windows only. If an install stopped here, update and press "Try this step again".

### Install and update
Run `kora self-update`, or use the install lines from the 0.8.0 notes below (MSI, `install.ps1`, .deb or `install.sh`). Your servers keep working. `kora panel restart` loads the new version of the background panel.

## Kora Installer v0.9.1

No more console windows flashing on Windows, and the framework starts first on `[pre]` servers.

### Fixed
- **Windows: console windows no longer flash up** every few seconds while the Kora app or panel is running. The tools Kora runs in the background now start hidden.
- **`[pre]` starts first.** On servers with the older folder layout (kora_lib, kora_sql, kora_core and kora_inventory in `[pre]`), a new install ensured `[compat]` before `[pre]`, so resources failed with `Could not find dependency kora_core`. `[pre]` is now always ensured first. Existing `server.cfg` lines are never moved: on a server that already has this problem, move `ensure [pre]` above the other folder `ensure` lines by hand.

### Changed
- **The resource list always comes from GitHub.** Installing, adding resources and updating read the live catalog and txAdmin recipe every time. If GitHub cannot be reached, the action stops and says why instead of using an out-of-date built-in copy.

### Install and update
Run `kora self-update`, or use the install lines from the 0.8.0 notes below (MSI, `install.ps1`, .deb or `install.sh`). Your servers keep working. `kora panel restart` loads the new version of the background panel.

## Kora Installer v0.9.0

The recipe decides what Kora installs, and install problems come as one list.

### What is new
- **What gets installed comes from the txAdmin recipe.** The same file a txAdmin deploy uses now drives the installer, so the two cannot drift apart. A copy is built in for offline use.
- **Pick by group.** What a pick needs comes along, and two resources that replace each other cannot be picked together.
- **All install problems at once.** GitHub sign-in (when you fork), Cfx.re account, licence key, database and folder rights are checked together before anything is created, each with what to do next.
- **Force update tells you if your changes still fit.** Kora checks the changes it put aside against the new version and says whether `git stash pop` is safe. It never pops for you.
- **Clones wait for GitHub** when it asks Kora to slow down, and say so.

### Changed
- `kora install` needs `--cfx-user` or `--cfx-identifier`, like the panel.

### Install and update
Run `kora self-update`, or use the install lines from the 0.8.0 notes below (MSI, `install.ps1`, .deb or `install.sh`). Your servers keep working.

## Kora Installer v0.8.6

### What is new
- **The install wizard asks for your Cfx.re account first.** "Get set up" now has three items: your licence key, your Cfx.re account and GitHub. Type your forum.cfx.re username and press "Check and save". That account becomes the txAdmin admin of every server you install from the panel, so you sign in to txAdmin with Cfx.re. The generated local admin is no longer offered from the panel (`kora install` on the command line is unchanged).

### Fixed
- **Linux installs from Kora Panel no longer stop at "Register the background service"** with "cannot write install state: Permission denied". The server's service now runs as you, the owner of the server folder, and the folder stays yours.
- Settings, "Remembered answers": the list is now valid HTML for screen readers.

### Install and update
Run `kora self-update`, or use the install lines from the 0.8.0 notes below (MSI, `install.ps1`, .deb or `install.sh`). Your servers keep working. `kora panel restart` loads the new version of the background panel.

## Kora Installer v0.8.5

Sign-in links that work, and Tailscale that tells you what is wrong.

### What is new
- **Sign-in links no longer fail when two accounts run Kora on one computer.** If another account's Kora Panel already uses port 47120, yours now moves to the next free port and Kora tells you whose panel it is. Before, your panel kept failing to start, and the links Kora printed were refused by the other panel.
- **Links last 30 minutes and survive a restart.** Each link still works once. Opening it again in a browser that is already signed in just carries on, and an expired link no longer counts towards the "too many attempts" lock.
- **Tailscale says why it did not let you in.** If your Tailscale account is not on the panel's list, the page now says so (and which account it saw) instead of showing an empty sign-in form.
- **`kora panel status`.** One command that checks your panel and Tailscale, and prints the command that fixes each problem it finds.

### Install and update
Run `kora self-update`, or use the install lines from the 0.8.0 notes below (MSI, `install.ps1`, .deb or `install.sh`). Your servers keep working. Links keep working straight after the update; `kora panel restart` loads the new version of the background panel. If anything looks wrong, `kora panel status` says what to do.

## Kora Installer v0.8.4

### What is new
- **Get set up.** Before installing a server, Kora now checks that your Cfx.re licence key is saved and GitHub is signed in. If not, the install wizard opens on a short checklist where you finish both, then carries on by itself. Only the wizard waits: every other page, and adding an existing server, work as before.

### Install and update
Run `kora self-update`, or use the install lines from the 0.8.0 notes below (MSI, `install.ps1`, .deb or `install.sh`). Your servers keep working.

## Kora Installer v0.8.3

Fixes on top of 0.8.2, from the first testers.

### What is new
- **Schedule no longer says "Off" when it is on.** If Kora cannot see the scheduled job from the panel, it now says so with a warning instead of showing the schedule as off.
- **Backup settings works** from the Backups tab: it takes you to the settings card.
- **Contribute to Kora** in Settings: the three steps to open a pull request.

### Install and update
Run `kora self-update`, or use the install lines from the 0.8.0 notes below (MSI, `install.ps1`, .deb or `install.sh`). Your servers keep working.

## Kora Installer v0.8.2

Fixes and small additions on top of 0.8.1.

### What is new
- **Force restart after an update.** When the panel runs in a terminal window it cannot restart itself, so the update used to end with "stop it and run `kora panel` again". There is now a **Force restart** button: the new version starts in the background (no window) and the page reconnects.
- **Browse... for the server folder** in the install wizard. It opens the normal folder window, in the desktop app or when the browser is on the same computer as Kora.
- **"Players cannot join my server"**: a step-by-step troubleshooting page (server, firewall, router port forwarding, internet providers that share one address, test from outside), linked from the "Can players reach this server?" card.
- **Uninstall now cleans up the per-user install.** `kora uninstall` (and the panel's Uninstall) also removes the start-up entry, `kora.exe` and its PATH entry, and the Windows Firewall rules for `kora.exe` (needs Administrator; otherwise Kora prints the command to run). Your servers and Kora's own records are kept unless you ask to delete them.

### Install and update
Run `kora self-update`, or use the install lines from the 0.8.0 notes below (MSI, `install.ps1`, .deb or `install.sh`). Your servers keep working.

## Kora Installer v0.8.1

A small Windows fix on top of 0.8.0.

### What is new
- **No more antivirus warning about the panel's start-up file (Windows).** Kora used to start its background panel from a small script file (`Kora Panel.vbs`) in your Startup folder, and some antivirus products reported that file as a trojan. The panel now starts from a normal per-user start-up entry that runs `kora.exe` itself, with no console window and no script. The old file is removed the next time the service is set up, and by `kora panel --remove-service`.

### Install and update
Run `kora self-update`, or use the install lines from the 0.8.0 notes below (MSI, `install.ps1`, .deb or `install.sh`). Nothing else changes; your servers keep working.

If your antivirus already quarantined `Kora Panel.vbs`, you can ignore that: updating replaces it.

## Kora Installer v0.8.0

Install and manage a Kora FiveM server from your browser. Run `kora` (or open the Kora shortcut) and the panel opens.

### Install
**Windows:** download `kora-windows-x86_64.msi` from this page and run it. This is the recommended way: Windows asks for an administrator's approval once, and after that Kora never asks again. Or run the one-line installer in PowerShell, which offers the MSI first:
```powershell
irm https://github.com/KoraFiveM/kora-installer/releases/latest/download/install.ps1 | iex
```
The per-user install still works without administrator rights (answer "n", or use `-PerUser`); the panel then offers to add the administrator service later.

**Linux:** download `kora-linux-x86_64.deb` (Debian and Ubuntu) and install it with `sudo apt install ./kora-linux-x86_64.deb`, or use the one-liner, which offers the same:
```sh
curl -fsSL https://github.com/KoraFiveM/kora-installer/releases/latest/download/install.sh | sh
```
Already have Kora? Run `kora self-update`, or use the install line again.

### What is new
- **One administrator approval, then no more prompts.** A small Kora administrator service (installed by the MSI or the .deb) does the few things that need administrator rights: services, firewall rules, databases and updating Kora. The permission prompt on every install, and the optional Linux helper, are gone.
- **"Production" and "Development" are gone.** A server now has two plain choices: where its resources come from (plain copies, or your own copies on GitHub) and which versions it follows (released or latest).
- **A page for every resource.** Update, start, stop and restart one resource, work with pull requests, changes, issues and releases, and see "Restart needed" until the server really has the new version.
- **Backups, restore and moving a server.** Back up a server (optionally with a password), restore it with one click and an undo, schedule backups, and bring a server to another computer, Windows or Linux.
- **Run a server in a container (Linux).** With Podman or Docker, a server and its database can run in containers instead of as a system service.
- **Safer remote access.** The panel serves HTTPS, and people you invite sign in with a passkey or one-time codes instead of a token link. API tokens are for scripts only.
- **A proper data store and an activity log.** Kora's own data is in one database file, so two things at once can no longer overwrite each other. Settings shows an activity log of what was changed, by whom. Saved licence keys can live in your system keychain.
- **Can players reach my server?** A checklist for the server, firewall, router and internet, with optional automatic port forwarding. Open txAdmin from another computer through the panel.
- **The Kora desktop app (optional).** A tray icon that shows whether your servers are healthy, and a window for the panel, with notifications.
- **Support bundle.** One file you can look through first and send when you need help. Kora never uploads it, and secrets are removed.
- **Languages and accessibility.** The panel can be shown in German (beta), and works better with keyboards and screen readers.

### Upgrading from 0.7.x
Your servers are not changed and keep working.

**Windows**
1. Run the MSI (or the one-line installer). It installs the administrator service and sets your earlier per-user copy of Kora aside (kept with `.previous` added to its name).
2. Other accounts that should use the panel's administrator parts are allowed with `kora service allow <account>` from an administrator window (the account that installed is allowed already).
3. Open Kora from the Start Menu: the first start moves your data into the new store (see below).

**Linux**
1. Install the .deb (or run the one-liner). It removes the old helper; accounts that were allowed stay allowed. Servers set up the old way are recorded as yours.
2. Add other accounts with `sudo kora service allow <account>`.

**Both**
- Kora's data (server list, saved keys, remembered names, stopped installs, remote settings) moves into `store/kora.db`. The old files are kept in `store/before-sqlite/`. `kora store export-json` writes the old files again if you ever go back to 0.7.
- "Production" is now "plain copies, released versions" and "Development" is "own copies, latest changes". `kora install --mode prod|dev` still works.
- People who signed in remotely with a token link are asked to set up a passkey or one-time codes. Their old token still works in a script.
- `kora helper` and `kora admin-worker` are gone. Sizes in the panel are now shown in decimal units (kB, MB, GB).

### Known limitations
- The Windows and desktop downloads are not code-signed yet, so Windows SmartScreen may warn you. Check the SHA-256 file next to each download if you want to be sure.
- German is a machine-assisted beta; wording may be rough in places.
- Container mode is Linux only, and a server cannot yet be switched between a service and a container in place.
- On a very slow connection the MariaDB download used by `--db install` can take a very long time.

Full list of changes: [CHANGELOG.md](https://github.com/KoraFiveM/kora-installer/blob/main/CHANGELOG.md).

## Kora Installer v0.7.0

Install and manage a Kora FiveM server from your browser. Run `kora` (or double-click the Kora shortcut) and the panel opens.

### Install
Linux:
```sh
curl -fsSL https://github.com/KoraFiveM/kora-installer/releases/latest/download/install.sh | sh
```
Windows (PowerShell):
```powershell
irm https://github.com/KoraFiveM/kora-installer/releases/latest/download/install.ps1 | iex
```
Already have Kora? Run `kora self-update`, or use the install line again.

### What is new
- **The panel is now the only way in.** The terminal screens are gone. `kora` makes sure the panel is running and opens it in your browser; with no servers yet it opens straight into the install wizard. Nothing about getting started needs "Run as administrator".
- **Shortcuts that belong to you.** The installer adds a Start Menu and Desktop shortcut on Windows, and a launcher in the applications menu on Linux desktops. They open the panel. No more "Kora app" in Program Files.
- **Errors tell you what to do.** When a step fails, the panel says what happened in plain words and offers buttons: try the step again, skip it (when that is safe), sign in to GitHub, install what is missing. No more "close this window and start again".
- **Saved licence keys.** Keep your keys under names ("Main", "Test server") and pick one when you install. Change a server's key later from its Overview tab. Keys are kept in a private file in Kora's folder (plain text, readable only by you) and the panel only ever shows the last four characters.
- **Kora brings its own Git and GitHub CLI** for Development servers (Windows and Linux), downloaded and checked for you. No winget and no restart of your windows. The new **System check** page shows what is ready and fixes what is not.
- **Branches and pull requests.** On a Development server you can switch a resource to another branch or try a pull request from the GitHub tab, one at a time or several at once. Your own changes are never lost, and updates leave a switched resource alone.
- **Quick buttons on every server:** Open txAdmin, Open folder (Copy path when you are not at that computer) and Copy connect address.
- **Remote access.** Administrators who sign in over Tailscale can now install and manage servers without a switch. For sign-in tokens, installing works by default; deleting servers and similar actions still need `kora panel remote-actions on`.

- **Windows asks for permission once, and the install carries on.** An install from the panel no longer stops at "run this command as administrator". Windows shows its normal permission prompt once when the install starts, for the service, the firewall and the database. If you say no, or nobody is at the computer, you can ask again, carry on without those parts, or see the command to run. The prompt can appear as a flashing shield in the taskbar.

### Upgrading from 0.6.x
Servers you already have are not changed.

**Windows**
1. Run `kora self-update` or the install line above. Kora makes the new shortcuts for you.
2. Open Kora, go to **Settings** and press **Tidy up old shortcuts** (the servers screen shows a notice too). That removes the old "Kora app" copy in Program Files and its administrator shortcuts. It needs administrator rights once, so the panel shows the command to run (`kora uninstall --app --yes`) or you can run it yourself from an administrator window.
3. From now on open Kora from the Start Menu or the Desktop shortcut, not as administrator.
4. `kora install` from the command line now puts new servers in `C:\Kora\<name>` (it used to be `%USERPROFILE%\kora\<name>`), the same as the panel.

**Linux**
1. Run `kora self-update` or the install line above. On a desktop it adds a launcher to your applications menu (skip it with `KORA_NO_SHORTCUTS=1`).
2. If the old machine-wide copy is still in `/opt/kora`, tidy it up from Settings, or run `sudo kora uninstall --app --yes`.

**Things that behave differently**
- `kora manager` and `kora install` with no options now just open the panel. `kora install` with options still installs without asking, for scripts.
- `kora app uninstall` removes only your own shortcuts. The old machine-wide app goes with `kora uninstall --app`.
- The panel's error messages in the API now carry more detail and new, more specific codes. If you script against the panel's API, see the changelog.

Full list of changes: [CHANGELOG.md](https://github.com/KoraFiveM/kora-installer/blob/main/CHANGELOG.md).
