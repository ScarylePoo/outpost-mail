#!/usr/bin/env python3
"""End-to-end self-test of the Outpost app (Linux).

Starts a throwaway Dovecot as the current user, puts some mail in it, runs the
real app against it in self-test mode, delivers one more message while the
window is open, and prints what the window showed.

    python3 tools/app-selftest.py [path/to/outpost]

Needs Dovecot 2.4 and a built app (`npm run build -- --no-bundle`). Uses only
temporary directories and a local port; touches no real mail or passwords.

Under WSL it can also test the Windows build: pass the path to outpost.exe.
The Windows app then reaches the Dovecot inside WSL through localhost.
"""

import base64
import imaplib
import json
import os
import shutil
import socket
import socketserver
import subprocess
import sys
import tempfile
import threading
import time

APP = sys.argv[1] if len(sys.argv) > 1 else "target/release/outpost"
DOVECOT = "/usr/sbin/dovecot"
PASSWORD = "testpass"


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


SENT = []
# The mail server's port. For the second account the server pretends to be
# Gmail, and Gmail files what is sent through it in the sender's Sent folder
# itself; Outpost, knowing that, does not upload a copy of its own.
FILES_SENT_MAIL = None


class FakeSmtp(socketserver.StreamRequestHandler):
    """Accepts mail and keeps it. Delivers nothing anywhere."""

    def handle(self):
        say = lambda text: self.wfile.write((text + "\r\n").encode())
        say("220 selftest ready")
        sender, recipients = "", []
        while True:
            line = self.rfile.readline().decode(errors="replace").strip()
            upper = line.upper()
            if not line or upper == "QUIT":
                say("221 bye")
                return
            if upper.startswith("EHLO"):
                self.wfile.write(b"250-selftest\r\n250 AUTH PLAIN\r\n")
            elif upper.startswith("AUTH PLAIN"):
                ok = base64.b64decode(line[11:]).split(b"\0")[-1].decode() == PASSWORD
                say("235 welcome" if ok else "535 no")
            elif upper.startswith("MAIL FROM:"):
                sender, recipients = line[10:].strip("<>"), []
                say("250 ok")
            elif upper.startswith("RCPT TO:"):
                recipients.append(line[8:].strip("<>"))
                say("250 ok")
            elif upper == "DATA":
                say("354 go on")
                data = b""
                while True:
                    part = self.rfile.readline()
                    if part in (b".\r\n", b""):
                        break
                    data += part
                SENT.append((sender, recipients, data.decode(errors="replace")))
                user = sender.strip("<>").split("@")[0]
                if FILES_SENT_MAIL and user == "second":
                    try:
                        filing = imaplib.IMAP4("127.0.0.1", FILES_SENT_MAIL)
                        filing.login(user, PASSWORD)
                        filing.append("Sent", "(\\Seen)", None, data)
                        filing.logout()
                    except Exception as e:  # reported with the rest
                        SENT.append((sender, [], f"Subject: COULD NOT FILE THE SENT COPY: {e}"))
                say("250 accepted")
            else:
                say("502 not implemented")


class Threaded(socketserver.ThreadingMixIn, socketserver.TCPServer):
    allow_reuse_address = True
    daemon_threads = True


def gmail_front(server_port, everyone):
    """Makes the test mail server look like Gmail, as far as inbox categories
    go. Returns the port to connect to instead.

    It advertises Gmail's extensions, and answers a search for `category:x`
    with the messages that carry the header `X-Test-Category: x`. (Gmail
    keeps the category where a mail program cannot see it; the test keeps it
    in a header.)"""
    listener = socket.socket()
    listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    listener.bind(("0.0.0.0" if everyone else "127.0.0.1", 0))
    listener.listen(16)

    def pipe(source, target, find, put):
        try:
            while data := source.recv(65536):
                target.sendall(data.replace(find, put))
        except OSError:
            pass
        for s in (source, target):
            try:
                s.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

    def accept():
        while True:
            client, _ = listener.accept()
            server = socket.create_connection(("127.0.0.1", server_port))
            for args in (
                (client, server, b'X-GM-RAW "category:', b'HEADER X-Test-Category "'),
                (server, client, b"CAPABILITY IMAP4rev1 ", b"CAPABILITY IMAP4rev1 X-GM-EXT-1 "),
            ):
                threading.Thread(target=pipe, args=args, daemon=True).start()

    threading.Thread(target=accept, daemon=True).start()
    return listener.getsockname()[1]


# A one-pixel PNG, served to find out whether a message's pictures load.
PIXEL = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="
)
PICTURES = []


class Pictures(socketserver.StreamRequestHandler):
    """A web server with one picture on it. Counts how often it is asked."""

    def handle(self):
        line = self.rfile.readline().decode(errors="replace").strip()
        while self.rfile.readline().strip():
            pass
        PICTURES.append(line)
        self.wfile.write(
            b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nConnection: close\r\n"
            + f"Content-Length: {len(PIXEL)}\r\n\r\n".encode() + PIXEL
        )


def message(n, subject, body, html=False, category=None):
    kind = "Content-Type: text/html; charset=utf-8\r\n" if html else ""
    if category:
        kind += f"X-Test-Category: {category}\r\n"
    return (
        # Sender checks as the receiving server would record them. Message 2
        # is a forgery: it fails.
        f"Authentication-Results: mx.selftest.example; "
        f"dmarc={'fail' if n == 2 else 'pass'} header.from=example.com\r\n"
        f"From: Sender {n} <sender{n}@example.com>\r\nTo: tester@example.com\r\n"
        f"Subject: {subject}\r\nDate: Mon, 2 Nov 2026 09:{n:02}:00 +0000\r\n"
        f"Message-ID: <{n}@selftest>\r\n{kind}\r\n{body}\r\n"
    ).encode()


def main():
    if not os.path.exists(DOVECOT):
        sys.exit("Dovecot is not installed.")
    if not os.path.exists(APP):
        sys.exit(f"No app at {APP}. Build it first, or pass its path.")
    windows = APP.lower().endswith(".exe")
    work = tempfile.mkdtemp(prefix="outpost-selftest-")
    # The Windows app needs its files somewhere Windows can see.
    shared = tempfile.mkdtemp(prefix="outpost-selftest-", dir="/mnt/c/Users/Public") if windows else work

    def native(path):
        return subprocess.check_output(["wslpath", "-w", path], text=True).strip() if windows else path

    port = free_port()
    user = subprocess.check_output(["id", "-un"], text=True).strip()
    group = subprocess.check_output(["id", "-gn"], text=True).strip()
    version = subprocess.check_output([DOVECOT, "--version"], text=True).split()[0]
    for sub in ("run", "state", "home"):
        os.makedirs(os.path.join(work, sub))
    os.makedirs(os.path.join(shared, "data"))
    conf = os.path.join(work, "dovecot.conf")
    with open(conf, "w") as f:
        f.write(f"""dovecot_config_version = {version}
dovecot_storage_version = {version}
base_dir = {work}/run
state_dir = {work}/state
instance_name = outpost-selftest-{port}
log_path = {work}/dovecot.log
protocols = imap
listen = {'*' if windows else '127.0.0.1'}
default_internal_user = {user}
default_internal_group = {group}
default_login_user = {user}
first_valid_uid = 1
ssl = no
auth_allow_cleartext = yes
mail_driver = maildir
mail_home = {work}/home/%{{user}}
mail_path = ~/Maildir
mail_uid = {user}
mail_gid = {group}
passdb static {{
  password = {PASSWORD}
}}
userdb static {{
}}
namespace inbox {{
  inbox = yes
  separator = /
  mailbox Sent {{
    special_use = \\Sent
    auto = subscribe
  }}
  mailbox Trash {{
    special_use = \\Trash
    auto = subscribe
  }}
}}
service imap-login {{
  chroot =
  inet_listener imap {{
    port = {port}
  }}
  inet_listener imaps {{
    port = 0
  }}
}}
service anvil {{
  chroot =
}}
service imap {{
  chroot =
}}
service stats {{
  chroot =
}}
""")
    quiet = dict(stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.run([DOVECOT, "-c", conf], check=True, **quiet)
    try:
        for _ in range(100):
            try:
                other = imaplib.IMAP4("127.0.0.1", port)
                break
            except OSError:
                time.sleep(0.1)
        other.login("tester", PASSWORD)
        other.create("Projects")
        for n in range(1, 6):
            other.append("INBOX", "(\\Seen)" if n % 2 else "", None, message(n, f"Selftest message {n}", f"Body {n} with a zebra in it."))
        # A formatted message with a picture on the internet and a link, and
        # a plain one with addresses written out in it.
        host = subprocess.check_output(["hostname", "-I"], text=True).split()[0] if windows else "127.0.0.1"
        pictures = Threaded(("0.0.0.0" if windows else "127.0.0.1", 0), Pictures)
        threading.Thread(target=pictures.serve_forever, daemon=True).start()
        other.append("INBOX", "(\\Seen)", None, message(
            6, "Selftest message 6",
            f'<p>A picture: <img src="http://{host}:{pictures.server_address[1]}/pixel.png" width="40" height="40"></p>'
            '<p>And <a href="https://example.com/offer?id=6"><b>a link</b></a>.</p>',
            html=True,
        ))
        # Laid out far wider than any reading pane, the way newsletters are:
        # a wrapper table holding a fixed width, two wide columns in it, a
        # part meant for phones only, and a small table that fits as it is.
        other.append("INBOX", "(\\Seen)", None, message(
            0, "Selftest message 0",
            '<table width="1800" style="min-width:1800px"><tr><td width="1800">'
            '<table width="1800"><tr><td width="900" id="l"><div style="width:880px">Left column of a wide message</div></td>'
            '<td width="20">&nbsp;</td><td style="display:none">Phones only</td>'
            '<td width="880"><img width="700" style="height:40px" src="data:image/gif;base64,R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw==">'
            '<a href="https://example.com/wide"><b>edge</b></a></td></tr></table>'
            '<table><tr><td width="20"><i>1</i></td><td><u>A footnote beside its number</u></td></tr></table>'
            '</td></tr></table>',
            html=True,
        ))
        other.append("INBOX", "(\\Seen)", None, message(
            7, "Selftest message 7",
            "See https://example.com/page?x=1, or www.example.org (the old site).\r\nWrite to help@example.com.",
        ))
        other.append("Projects", "", None, message(9, "Project note", "No striped animals here."))
        # The second account reaches the server through a front that makes
        # it look like Gmail, which would have sorted two of these three.
        sorted_mail = imaplib.IMAP4("127.0.0.1", port)
        sorted_mail.login("second", PASSWORD)
        sorted_mail.append("INBOX", "", None, message(30, "Half price this week", "An offer.", category="promotions"))
        sorted_mail.append("INBOX", "(\\Seen)", None, message(31, "Your parcel is on its way", "A notice.", category="updates"))
        sorted_mail.append("INBOX", "", None, message(32, "Lunch on Friday", "From a person."))
        sorted_mail.logout()

        # From Windows, the server inside WSL is reached at WSL's own address.
        smtp = Threaded(("0.0.0.0" if windows else "127.0.0.1", 0), FakeSmtp)
        threading.Thread(target=smtp.serve_forever, daemon=True).start()
        # A throwaway calendar and contacts server too, if Radicale is here.
        radicale, dav = start_radicale(work, host, windows)
        report = os.path.join(shared, "report.txt")
        global FILES_SENT_MAIL
        FILES_SENT_MAIL = port
        front = gmail_front(port, windows)
        env = dict(
            os.environ,
            OUTPOST_DATA=native(os.path.join(shared, "data")),
            OUTPOST_SHELL_TEST=native(report),
            # Lets these variables cross from WSL into a Windows program.
            WSLENV="OUTPOST_DATA:OUTPOST_SHELL_TEST:OUTPOST_PROBE_ACCOUNT",
            OUTPOST_PROBE_ACCOUNT=json.dumps({
                "host": host, "port": port, "gmailPort": front, "encrypted": False,
                "username": "tester", "password": PASSWORD, "remember": False,
                "sending": {
                    "name": "Self Test", "address": "tester@example.com",
                    "host": host, "port": smtp.server_address[1], "security": "plaintext",
                },
                "dav": dav,
            }),
            WEBKIT_DISABLE_DMABUF_RENDERER="1",
        )
        app = subprocess.Popen([APP], env=env, **quiet)
        deadline = time.time() + 180
        delivered = False
        while app.poll() is None and time.time() < deadline:
            if not delivered and os.path.exists(report) and open(report).read() == "READY":
                other.append("INBOX", "", None, message(30, "Arrived while open", "A late zebra."))
                delivered = True
            time.sleep(0.1)
        if app.poll() is None:
            app.kill()
            print("FAILED: the app did not finish in time.")
        print(open(report).read() if os.path.exists(report) else "FAILED: no report was written.")
        # What the app did must have reached the server.
        def on_server(folder):
            other.select(f'"{folder}"', readonly=True)
            _, data = other.uid("FETCH", "1:*", "(FLAGS BODY.PEEK[HEADER.FIELDS (SUBJECT)])")
            found = []
            for part in data or []:
                if isinstance(part, tuple):
                    flags = part[0].decode().split("FLAGS (")[1].split(")")[0]
                    flags = " ".join(sorted(f for f in flags.split() if not f.startswith("$") and f != "\\Recent"))
                    found.append((part[1].decode().replace("Subject: ", "").strip(), flags))
            return sorted(found)
        print("server INBOX:", on_server("INBOX"))
        print("server Trash:", on_server("Trash"))
        print("server Sent: ", on_server("Sent"))
        for sender, recipients, data in SENT:
            subject = next((l for l in data.splitlines() if l.startswith("Subject:")), "")
            said = "Written in the window." in data
            print(f"handed to the outgoing server: from {sender} to {recipients}; {subject}; body arrived: {said}")
        other.select("INBOX", readonly=True)
        _, kept = other.search(None, 'SUBJECT "Selftest message 3"')
        print("on the server the renamed message still has the sender's subject:", "yes" if kept[0].split() else "NO")
        print("picture server was asked:", PICTURES or "NOTHING")
        if not SENT:
            print("handed to the outgoing server: NOTHING")
        if dav:
            print("calendar server holds:", sorted(dav_summaries(dav)))
        else:
            print("calendar server: SKIPPED, Radicale is not installed")
        saved = os.path.join(shared, "data", "accounts", "tester", "account.json")
        if os.path.exists(saved):
            text = open(saved).read()
            print("account.json holds the password!" if PASSWORD in text else "account.json: saved, no password in it")
    finally:
        if "radicale" in locals() and radicale:
            radicale.kill()
        subprocess.run([DOVECOT, "-c", conf, "stop"], **quiet)
        shutil.rmtree(work, ignore_errors=True)
        shutil.rmtree(shared, ignore_errors=True)


def radicale_env():
    own = os.environ.get("OUTPOST_RADICALE", os.path.expanduser("~/outpost-dav"))
    return dict(os.environ, PYTHONPATH=own + os.pathsep + os.environ.get("PYTHONPATH", ""))


def dav_request(dav, method, path, body=b"", headers=None):
    import base64
    import urllib.request
    request = urllib.request.Request(f"http://127.0.0.1:{dav['port']}{path}", data=body or None, method=method, headers=headers or {})
    token = base64.b64encode(f"{dav['username']}:{dav['password']}".encode()).decode()
    request.add_header("Authorization", f"Basic {token}")
    with urllib.request.urlopen(request, timeout=10) as response:
        return response.read().decode()


def start_radicale(work, host, windows):
    """Starts a private Radicale with a calendar and an address book.
    Returns (process, details for the app), or (None, None) without it."""
    env = radicale_env()
    if subprocess.run([sys.executable, "-c", "import radicale"], env=env, capture_output=True).returncode != 0:
        return None, None
    import socket
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    storage = os.path.join(work, "radicale")
    os.makedirs(storage)
    users = os.path.join(work, "radicale-users")
    with open(users, "w") as f:
        f.write(f"tester:{PASSWORD}\n")
    process = subprocess.Popen(
        [sys.executable, "-m", "radicale", f"--server-hosts={'0.0.0.0' if windows else '127.0.0.1'}:{port}",
         f"--storage-filesystem-folder={storage}", "--auth-type=htpasswd", f"--auth-htpasswd-filename={users}",
         "--auth-htpasswd-encryption=plain", "--auth-delay=0"],
        env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    dav = {"url": f"http://{host}:{port}/", "port": port, "username": "tester", "password": PASSWORD}
    mkcol = ('<d:mkcol xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:card="urn:ietf:params:xml:ns:carddav">'
             '<d:set><d:prop><d:resourcetype><d:collection/>%s</d:resourcetype><d:displayname>%s</d:displayname></d:prop></d:set></d:mkcol>')
    for _ in range(100):
        try:
            dav_request(dav, "MKCOL", "/tester/diary/", (mkcol % ("<c:calendar/>", "Diary")).encode(), {"Content-Type": "application/xml"})
            break
        except OSError:
            time.sleep(0.1)
    dav_request(dav, "MKCOL", "/tester/people/", (mkcol % ("<card:addressbook/>", "People")).encode(), {"Content-Type": "application/xml"})
    card = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:dana\r\nFN:Dana Dubois\r\nN:Dubois;Dana;;;\r\nEMAIL:dana@example.com\r\nEND:VCARD\r\n"
    dav_request(dav, "PUT", "/tester/people/dana.vcf", card.encode(), {"Content-Type": "text/vcard"})
    return process, dav


def dav_summaries(dav):
    """The titles of everything in the test calendar, as the server has it."""
    import re
    listing = dav_request(dav, "PROPFIND", "/tester/diary/", b"", {"Depth": "1"})
    found = []
    for href in re.findall(r"<[^>]*href>([^<]+\.ics)<", listing):
        text = dav_request(dav, "GET", href)
        kind = "task" if "BEGIN:VTODO" in text else "event"
        for line in text.splitlines():
            if line.startswith("SUMMARY:"):
                found.append(f"{kind}: {line[8:]}")
    return found


if __name__ == "__main__":
    main()
