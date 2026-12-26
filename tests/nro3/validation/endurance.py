"""Measure one BSD process during a scripted run. Compare matched OFF/ON passes."""
import argparse
import math
from pathlib import Path
import re
from statistics import median
import subprocess
import time

from campaign import load_plan, plain, verify, write_new
from capture import digest, read, require
from playback import verify_script


def monitor(out, seconds):
    plan = load_plan(out)
    require(60 <= seconds <= 7200 and not (out/"finish.json").exists(), "Durée ou séance invalide")
    diag = plain(Path(plan["sd"])/"slight/diag.txt")
    with diag.open("rb") as f:
        header = f.read(2048)
    require(("build=nro3-"+plan["config"]["build"]).encode() in header
            and digest(diag) != plan["previous"], "Ouvrir une nouvelle partie avant la mesure")
    command = """
    $p = @(Get-Process -Name Ryujinx -ErrorAction Stop)
    if ($p.Count -ne 1) { exit 1 }
    Write-Output "$($p[0].Id) $($p[0].StartTime.Ticks) $($p[0].WorkingSet64) $($p[0].PrivateMemorySize64)"
    """
    samples = []
    start = time.monotonic()
    while True:
        stats = subprocess.check_output(["powershell.exe","-NoProfile","-NonInteractive","-Command",command])
        pid, birth, rss, private = map(int, stats.split())
        now = time.monotonic()
        samples.append([round(now-start,3),pid,birth,rss,private,diag.stat().st_size])
        if now-start >= seconds+1:
            break
        time.sleep(5)
    write_new(out/"memory.json", dict(run=plan["config"]["run"], samples=samples))


def profile(raw, memory, client, duration):
    points = memory["samples"]
    require(len(points) >= 3 and points[-1][0]-points[0][0] >= duration
            and all(a[1:3] == b[1:3] and 0 < b[0]-a[0] <= 12 and a[5] <= b[5]
                    for a,b in zip(points,points[1:]))
            and all(p[3] > 0 and p[4] > 0 for p in points), "Processus relancé, durée ou suivi incomplet")
    start, end = points[0][5], points[-1][5]
    require(0 <= start < end <= len(raw), "Journal tronqué")
    text = raw[start:end].decode("utf-8", errors="replace")
    perf = re.findall(r"^PERF n=600 p50/p95/p99 driver_ms=[\d.]+/([\d.]+)/[\d.]+ gap_ms=[\d.]+/([\d.]+)/", text, re.M)
    tcp = re.findall(r"^TCP frame=(\d+) .*?dropped=(\d+) .*?send_errors=(\d+) ", text, re.M)
    require(len(perf) >= duration // 10 - 1 and abs(len(tcp)-len(perf)) <= 1
            and all(int(b[0]) == int(a[0])+600 for a,b in zip(tcp,tcp[1:]))
            and all(int(lost) == int(errors) == 0 for _,lost,errors in tcp),
            "Fenêtres de performance, pertes TCP ou progression non conformes")
    sent = client["sent"]
    require(len(sent) >= 2 and sent[-1]["sent_ms"]-sent[0]["sent_ms"] >= (duration-20)*1000,
            "Publications trop courtes")
    p95 = sorted(s["ms"] for s in sent)[math.ceil(len(sent)*0.95)-1]
    result = dict(ack_ms=p95, driver_ms=max(float(v[0]) for v in perf),
                  gap_ms=max(float(v[1]) for v in perf))
    for k,i in (("rss",3),("private",4)):
        result[k+"_peak_mib"] = max(p[i] for p in points)/2**20
        result[k+"_growth_mib"] = (median(p[i] for p in points[-3:])-median(p[i] for p in points[:3]))/2**20
    return result


def compare_load(paths, build):
    require(len(paths) == 7, "Trois paires OFF/ON et une heure instrumentée requises")
    reports, runs = [], set()
    for i, out in enumerate(paths):
        plan, rows = verify(out, build)
        cfg = plan["config"]
        require(cfg["run"] not in runs and plan["mode"] == ("off" if i in (0,2,4) else "live"),
                "Session de charge réutilisée ou mauvais mode")
        runs.add(cfg["run"])
        if not i:
            base = plan
        require(all(plan[k] == base[k] for k in ("before","project","registered","limits"))
                and plan["registered"] is not None and plan["script"]
                and plan["script"]["sessions"] == base["script"]["sessions"]
                and (i == 6 or plan["script"] == base["script"]), "Charges non comparables")
        duration = 3600 if i == 6 else 60
        client, memory = read(out/"client.json"), read(out/"memory.json")
        verify_script(plan, rows, client)
        require(memory["run"] == cfg["run"], "Suivi mémoire étranger")
        if rows:
            require(cfg["stride"] == 60 and cfg["ticks"] >= duration*60
                    and (rows[-1]["time"]-rows[1]["time"])/19_200_000 >= duration-1,
                    "Temps d’entraînement insuffisant")
            if i == 6:
                require(sum(r["event"] == "restored" for r in rows) >= 2 and
                        len({s["message"] for s in client["sent"]}) >= 2,
                        "Alternance et reconnexion non démontrées")
        metrics = profile((out/"diag.txt").read_bytes(), memory, client, duration)
        reports.append(metrics)
    limits = base["limits"]
    for field in reports[0]:
        delta = median(r[field]-l[field] for l,r in zip(reports[:6:2],reports[1:6:2]))
        require(max(r[field] for r in reports) <= limits["max"][field]
                and delta <= limits["overhead"][field], f"Seuil dépassé pour {field}")
    return reports


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("out", type=Path)
    cli.add_argument("seconds", type=int)
    args = cli.parse_args()
    monitor(args.out, args.seconds)
