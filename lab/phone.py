# SPDX-License-Identifier: GPL-2.0-or-later
"""A disposable client of the same API used by Lumo Remote."""

import http.client
import json
import os
import socket
import ssl
import uuid


class Declined(Exception):
    pass


def network_stream(control):
    if control is None:
        raise OSError("No virtual network")
    control.sendall(b"C")
    response, fds, flags, _ = socket.recv_fds(control, 1, 1)
    if response != b"C" or flags & socket.MSG_CTRUNC or len(fds) != 1:
        for fd in fds:
            os.close(fd)
        raise OSError("The private link was closed")
    return socket.socket(fileno=fds[0])


class Phone:
    def __init__(self, board, bluetooth):
        self.open = board.radio.connect if bluetooth else lambda: network_stream(board.network)
        self.certificate = None
        self.identity = {"DEVICE_ID": str(uuid.uuid4()), "DEVICE_NAME": "Lab phone"}
        self.challenge = None
        self.auth = None

    def request(self, path, body=None, *, authorized=False):
        payload = b"" if body is None else json.dumps(body, separators=(",", ":")).encode()
        method = "GET" if body is None else "PUT"
        header = (f"{method} {path} HTTP/1.1\r\nHost: lumo.local\r\n"
                  "Connection: close\r\nContent-Type: application/json\r\n"
                  f"Content-Length: {len(payload)}\r\n")
        if authorized:
            if not self.auth:
                raise Declined("Not paired")
            header += f"AUTH: {self.auth}\r\n"
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
        if self.certificate is None:
            # The disposable guest generates a new certificate per boot.
            # Only the public device-info read can establish first contact.
            if authorized or body is not None or path != "/state/device/deviceinfo":
                raise ValueError("Inspect the virtual TV first")
            context.check_hostname = False
            context.verify_mode = ssl.CERT_NONE
        else:
            context.load_verify_locations(cadata=self.certificate)
        with self.open() as raw:
            raw.settimeout(5)
            with context.wrap_socket(raw, server_hostname="lumo.local", suppress_ragged_eofs=False) as stream:
                current = stream.getpeercert(binary_form=True)
                if not current or (self.certificate is not None and self.certificate != current):
                    raise ssl.SSLError("Guest identity changed")
                stream.sendall(header.encode("ascii") + b"\r\n" + payload)
                with http.client.HTTPResponse(stream) as response:
                    response.begin()
                    if response.status != 200 or response.length is None or not 0 < response.length <= 8192:
                        raise ValueError("Unexpected HTTP response")
                    result = json.loads(response.read())
                if stream.recv(1):
                    raise ValueError("Unexpected trailing data")
        if result["STATUS"]["RESULT"] != "SUCCESS":
            raise Declined(result["STATUS"]["RESULT"])
        self.certificate = current
        return result

    def start(self):
        info = self.request("/state/device/deviceinfo")["ITEMS"][0]["VALUE"]
        if info["NAME"] != "Lumo TV" or info["SETTINGS_ROOT"] != "tv_settings":
            raise ValueError("Unexpected guest")
        self.challenge = self.request("/pairing/start", self.identity)["ITEM"]
        if self.challenge["CHALLENGE_TYPE"] != 1:
            raise ValueError("Unexpected challenge")

    def pair(self, digits):
        if not self.challenge or not (len(digits) == 4 and digits.isascii() and digits.isdigit()):
            raise ValueError("Enter the four digits on the TV")
        reply = self.request("/pairing/pair", {
            **self.identity,
            "PAIRING_REQ_TOKEN": self.challenge["PAIRING_REQ_TOKEN"],
            "CHALLENGE_TYPE": self.challenge["CHALLENGE_TYPE"],
            "RESPONSE_VALUE": digits,
        })
        token = reply["ITEM"]["AUTH_TOKEN"]
        if not isinstance(token, str) or len(token) != 64 or not token.isalnum() or not token.isascii():
            raise ValueError("Unexpected pairing reply")
        self.auth = token
        self.challenge = None

    def cancel(self):
        if self.challenge:
            self.request("/pairing/cancel", self.identity)
            self.challenge = None

    def key(self, codeset, code):
        self.request("/key_command/", {
            "KEYLIST": [{"ACTION": "KEYPRESS", "CODESET": codeset, "CODE": code}]
        }, authorized=True)
