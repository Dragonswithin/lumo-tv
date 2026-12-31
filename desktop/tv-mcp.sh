#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Connects an assistant on the owner's computer to the desktop on the TV: `lumo-desktop mcp` over SSH.
#
#   LUMO_TV_MAC='ADDRESS[|ADDRESS]' desktop/tv-mcp.sh
#
# LUMO_TV_MAC has the network hardware addresses of the TV, cable and Wi-Fi. Without it they come from
# the first line of ~/.config/lumo-tv/mac. The IP address is looked up at each start, because it can
# change. LUMO_TV_KEY is the SSH key, ~/.ssh/id_ecdsa_vizio_tv if it is not set.
#
# Standard input and output belong to the assistant. This opens no port, keeps nothing, and the three
# tools of the TV only read (docs/desktop.md, For assistants). It ends with either side.
set -euo pipefail
stop() { printf '%s\n' "$1" >&2; exit 1; }

list=${XDG_CONFIG_HOME:-$HOME/.config}/lumo-tv/mac
mac=${LUMO_TV_MAC:-}
[[ -n $mac || ! -r $list ]] || IFS= read -r mac < "$list"
[[ $mac =~ ^[0-9A-Fa-f:|]+$ ]] || stop 'Set LUMO_TV_MAC to the hardware address of the TV.'
address=$(ip -4 neigh | grep -iE -- "lladdr ($mac) " | grep -v FAILED | awk 'NR == 1 { print $1 }' || :)
[[ -n $address ]] || stop 'The TV is not on this network right now.'
exec ssh -T -o BatchMode=yes -o StrictHostKeyChecking=yes -o ConnectTimeout=8 \
    -i "${LUMO_TV_KEY:-$HOME/.ssh/id_ecdsa_vizio_tv}" "root@$address" '/system/bin/lumo-desktop mcp'
