"""Replay predeclared local Live messages on loopback. No file deployment."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import socket
import time

from campaign import ARM, inventory, load_plan, plain, write_new
from capture import decode, natural, pair, read, require

OPEN, CLOSE = b"<TCP_MESSAGE>", b"</TCP_MESSAGE>"


def fingerprint(msg):
    raw = json.dumps(msg, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()
    require(OPEN not in raw and CLOSE not in raw and len(raw) < 2097000, "Message invalide")
    return sha256(raw).hexdigest()


def steps(plan):
    script = plan["script"]
    require(plan["mode"] in ("live","off") and script and plan["registered"] is not None
            and 1 <= script["repeat"] <= 1000 and script["sessions"], "Scénario Live absent")
    for _ in range(script["repeat"]):
        for session in script["sessions"]:
            require(0 < len(session) <= 1024, "Session vide ou trop longue")
            for step in session:
                msg = step["message"]
                require(set(msg) <= {"rules", "partial_attacks_v1", "replace", "native_mechanics", "measure_v1"}
                        and "rules" in msg and step["expect"] in ("installed", "refused", "partial")
                        and 0 <= step["hold"] <= 120, "Publication non reconnue")
                fingerprint(msg)
            yield session


class Client:
    def __init__(self, sock, ids, base=True):
        self.base = base
        self.sock, self.ids = sock, sorted(ids)
        self.client, self.revision = 0, -1
        self.buf = b""
        self.last = time.monotonic()
        self.sock.settimeout(0.35)

    def send(self, **args):
        msg = {"nro2_live": dict(client=self.client, **args)}
        raw = json.dumps(msg, allow_nan=False, separators=(",", ":")).encode()
        self.sock.sendall(OPEN + raw + CLOSE)
        self.last = time.monotonic()

    def status(self, deadline):
        while time.monotonic() < deadline:
            if self.client and time.monotonic() - self.last > 1:
                self.send(status_v1=True)
            end = self.buf.find(CLOSE)
            if end < 0:
                try:
                    chunk = self.sock.recv(65536)
                except socket.timeout:
                    continue
                require(chunk and len(self.buf) < 64*1024*1024, "Déconnexion ou réponse trop longue")
                self.buf += chunk
                continue
            raw, self.buf = self.buf[:end], self.buf[end + len(CLOSE):]
            require(OPEN in raw, "Enveloppe incomplète")
            msg = decode(raw.split(OPEN, 1)[1])
            header = msg.get("header")
            if header not in ("GiveClientId", "Nro2Live", "TrainingFrame"):
                continue
            body = msg["body"]
            if isinstance(body, str):
                body = decode(body)
            if header == "GiveClientId":
                caps = body["GiveClientId"]
                require(not self.client and caps["client_id"] > 0 and caps["nro3_status_v1"]
                        and caps["training_frames_v1"] and caps["nro3_partial_attacks_v1"],
                        "Plugin incompatible")
                self.client = caps["client_id"]
                self.send(status_v1=True)
            elif self.client and body["client"] == self.client:
                if header == "TrainingFrame":
                    return header, body
                state = body["state"]
                require(body["base_installed"] is self.base and sorted(body["installed"]) == self.ids,
                        "Base ou mods actifs inattendus")
                if state["revision"] >= self.revision and not state["restoring"]:
                    self.revision = state["revision"]
                    return header, body
        raise TimeoutError("Aucune confirmation dans le délai")

    def confirm(self, generation, expect, previous):
        deadline = time.monotonic() + 30
        while True:
            header, body = self.status(deadline)
            if header != "Nro2Live":
                continue
            state = body["state"]
            if state["requested"] < generation:
                continue
            require(state["requested"] == generation, "Génération imprévue")
            rejected = bool(state["rejection"] or body["error"])
            if not rejected and state["active"] != generation:
                continue
            actual = "refused" if rejected else "partial" if body["attack_conflicts"] else "installed"
            require(actual == expect and state["active"] == (previous if rejected else generation),
                    "Résultat ou génération active inattendu")
            return state["active"]

    def hold(self, step, active):
        until = time.monotonic() + step["hold"]
        trigger = step.get("until")
        while time.monotonic() < until:
            try:
                header, b = self.status(until)
            except TimeoutError:
                break
            if header == "Nro2Live":
                require(b["state"]["active"] == active, "Changement inattendu")
            elif trigger and b["generation"] == active and all(b.get(k) == v for k,v in trigger.items()):
                return
        require(not trigger, "Déclencheur d’entraînement non observé")


def replay(out, port):
    plan = load_plan(out)
    sd = Path(plan["sd"])
    require(not (out/"finish.json").exists() and not (out/"client.json").exists()
            and inventory(sd) == plan["before"], "Installation modifiée ou séance terminée")
    if plan["mode"] == "live":
        require(read(plain(sd/ARM)) == plan["config"], "Session non armée")
    else:
        require(not plain(sd/ARM).exists(), "Mesure active sur le témoin")
    script = list(steps(plan))
    start = time.monotonic()
    log = dict(run=plan["config"]["run"], sent=[], complete=False)
    try:
        for i, session in enumerate(script):
            if i:
                time.sleep(2)
            with socket.create_connection(("127.0.0.1", port), timeout=5) as sock:
                client = Client(sock, plan["script"].get("replaceable", plan["registered"]),
                                bool(plan["registered"]))
                active = client.confirm(0, "installed", 0)
                for n, step in enumerate(session, 1):
                    t = time.monotonic()
                    entry = dict(client=client.client, generation=n, message=fingerprint(step["message"]),
                                 sent_ms=round((t-start)*1000, 3))
                    log["sent"].append(entry)
                    client.send(generation=n, **step["message"])
                    active = client.confirm(n, step["expect"], active)
                    entry.update(active=active, result=step["expect"], ms=round((time.monotonic()-t)*1000, 3))
                    client.hold(step, active)
        log["complete"] = True
    finally:
        write_new(out/"client.json", log)


def verify_script(plan, rows, log):
    require(log["complete"] is True and log["run"] == plan["config"]["run"], "Envois incomplets")
    sent = log["sent"]
    offset, previous, clients = 0, -1, set()
    for session in steps(plan):
        require(offset < len(sent), "Session absente")
        client = sent[offset]["client"]
        require(natural(client) and client > 0 and client not in clients, "Client réutilisé")
        clients.add(client)
        active = 0
        for n, step in enumerate(session, 1):
            require(offset < len(sent), "Envoi absent")
            s = sent[offset]
            if step["expect"] != "refused":
                active = n
            require(pair(s) == (client,n) and s["message"] == fingerprint(step["message"])
                    and s["result"] == step["expect"] and s["active"] == active
                    and s["sent_ms"] >= previous and 0 <= s["ms"] <= 31000,
                    "Publication ou confirmation incohérente")
            previous = s["sent_ms"]
            offset += 1
    require(len(sent) == offset, "Publication en trop")
    if plan["mode"] == "off":
        return
    received = [pair(r["data"]) for r in rows if r["event"] == "received"]
    results = [(pair(r["data"]), "partial" if r["data"]["partial"] else r["event"])
               for r in rows if r["event"] in ("installed", "refused")]
    require(received == list(map(pair, sent)) and results == [(pair(s), s["result"]) for s in sent],
            "Le journal du jeu ne correspond pas à celui du client")
    require(pair(rows[-1]) == (0,0), "Base non restaurée en fin de séance")


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("out", type=Path)
    cli.add_argument("--port", type=int, default=7878)
    args = cli.parse_args()
    replay(args.out, args.port)
    print("Envois confirmés. Attendre la fin de la capture avant de quitter.")
