# fritztui

A fast terminal UI (and small CLI) for configuring an AVM **FRITZ!Box**, written in Rust.
Single ~3 MB binary, no runtime dependencies, starts instantly.

```
 fritztui  FRITZ!Box 6591 Cable @ 192.168.178.1                                R  Restart box   ?  help
 1 Overview │ 2 Devices │ 3 Port forwards │ 4 Wi-Fi │ 5 Event log │ 6 System │ 7 All pages │ 8 Explorer
╭ Internet ──────────────────────────────────╮╭ Home network ─────────────────────────────────╮
│Status          connected                   ││Devices         27 online / 65 known           │
│Speed           ↓ 1.15 Gbit/s   ↑ 56.7 Mbit/s││Wi-Fi 2.4 GHz   on   MyWifi                    │
│IPv4            203.0.113.17                ││Guest Wi-Fi     off  FRITZ!Box Gastzugang      │
```

## Features

| Tab | What you can do |
|---|---|
| **Overview** | Internet status, public IPv4/IPv6, line speed, uptime, firmware & update status, Wi-Fi, port forwards |
| **Devices** | All known devices with online state, IP, MAC, type · rename · block/unblock internet · details · filter |
| **Port forwards** | Enable/disable, add, edit, delete rules · toggle exposed host |
| **Wi-Fi** | 2.4 GHz / 5 GHz / guest on/off · change SSID and password · connected clients |
| **Event log** | The box's system log, filterable |
| **System** | Model, FRITZ!OS, cable line info, energy, CPU temperature/load and RAM graphs · **restart** |
| **All pages** | Every page of the FRITZ!Box web interface (~120), with all the data behind it |
| **Explorer** | The REST API (`/api/v0/generic/*`) as a tree – edit any top-level or per-item value |

**Restart:** press `R` anywhere. fritztui triggers the reboot exactly like the web UI's
*System → Backup → Restart* button, then waits until the box is back and logs in again.
From scripts: `fritztui reboot --yes`.

Every write asks for confirmation first.

## Install

```sh
git clone https://github.com/<you>/fritztui && cd fritztui
cargo install --path .        # → ~/.cargo/bin/fritztui
```

## Configure

On first start fritztui asks for the password and offers to store it in
`~/.config/fritztui/config.json` (mode 600):

```json
{ "host": "192.168.178.1", "username": null, "password": "…" }
```

`username: null` uses the account the web UI pre-selects. Environment variables
`FRITZ_HOST`, `FRITZ_USER`, `FRITZ_PASSWORD` override the file.

## CLI

```
fritztui                      start the TUI
fritztui status               internet + box status
fritztui devices              list network devices
fritztui reboot [--yes]       restart the box
fritztui get <object>         REST GET  /api/v0/generic/<object>
fritztui put <path> '<json>'  REST PUT  /api/v0/generic/<path>
fritztui page <pid>           data of a classic web UI page (data.lua)
```

## Keys

| Key | Action |
|---|---|
| `1`–`8`, `tab` | switch tab |
| `R` | restart the FRITZ!Box |
| `F5`, `ctrl-r` | refresh (auto-refresh every 20 s) |
| `/` | filter (devices, log, pages) |
| `?` | help · `q` quit |
| Devices | `enter` details · `n` rename · `b` block · `o` hide offline |
| Ports | `space` on/off · `a` add · `e` description · `d` delete · `x` exposed host |
| Wi-Fi | `t` 2.4 GHz · `f` 5 GHz · `g` guest · `s` SSID · `w` password · `p` show password |

## How it works

No TR-064 needed. fritztui uses the same interfaces as the web UI:

* `login_sid.lua?version=2` – PBKDF2 challenge login (MD5 fallback for old firmware)
* `/api/v0/generic/<object>` – JSON REST API of FRITZ!OS 8 (GET/PUT/POST/DELETE)
* `data.lua?page=<pid>` – per-page data of the classic UI

Tested with a FRITZ!Box 6591 Cable on FRITZ!OS 8.25. Other models on FRITZ!OS 7.5+ should work;
REST objects that a model doesn't have simply return an error.

### Status / caveats

* Reading everything is tested. Of the writes, only a port-forward edit has been verified on a real box; the others
  (rename, block, Wi-Fi switches, adding rules, restart) use the same API the web UI uses but haven't been verified on
  every model – errors from the box are shown in the status line.
* Changes the box protects with **2-factor confirmation** (button press / phone) must be done in the web UI.
* *All pages* is read-only: the classic pages each have their own form format for saving.
  Use the *Explorer* tab to change REST-backed settings.

## License

MIT
