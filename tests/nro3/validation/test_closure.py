from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest

import closure
from capture import digest, read
from closure import check_matrix, template, audit, validate_item
from endurance import profile

BUILD, TREE = "a"*40, "b"*40
PINS = read(check_matrix.HERE / "required.json")
NAMES = sorted({name for names in PINS.values() for name in names})
REPORT = "".join(f"test {name} ... ok\n" for name in NAMES)
MATRIX = closure.MATRIX.read_text(encoding="utf-8")


class Matrix(unittest.TestCase):
    def test_witness_substitutions_removals_and_duplicates(self):
        self.assertEqual(check_matrix.check(REPORT),PINS)
        for key,names in PINS.items():
            row = next(s for s in MATRIX.splitlines() if s.startswith("| "+key+" |"))
            for replacement in ("", row+"\n"+row, row.replace(names[0],"texture::unrelated")):
                with self.subTest(key=key), self.assertRaises(ValueError):
                    check_matrix.check(REPORT+"test texture::unrelated ... ok\n",MATRIX.replace(row,replacement))

    def test_all_required_results_are_unambiguous(self):
        for name in NAMES:
            line = f"test {name} ... ok\n"
            for replacement in ("", line.replace(" ok"," ignored"), line*2, line+line.replace(" ok"," FAILED")):
                with self.subTest(name=name), self.assertRaises(ValueError):
                    check_matrix.check(REPORT.replace(line,replacement))


class Closure(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.spec = template(BUILD)
        self.report = self.root/"editor-tests.txt"
        self.report.write_text(REPORT)
        self.save("editor-build.json",dict(build=BUILD,tree=TREE,report=digest(self.report)))
        jobs = {}
        for i,k in enumerate(("Skyline builds","Editor tests","Live regressions")):
            jobs[k] = dict(head_sha=BUILD,name=k,id=i,conclusion="success",event="pull_request",
                           html_url=f"https://github.com/Deklou/Direct_Visionary/actions/runs/{i}")
        self.save("workflows.json",jobs)

    def save(self,name,body):
        path = self.root/name
        path.write_text(json.dumps(body),encoding="utf-8")
        return digest(path)

    def check(self,decisions=None):
        self.save("closure.json", self.spec)
        return audit(self.root,BUILD,TREE,decisions)

    def evidence(self,key):
        row = self.spec["items"][key]
        note = dict(build=BUILD,id=key,outcome="confirmed",source=self.report.name,
                    expected="A",observed="A",source_sha256=digest(self.report),witness="B")
        sha = self.save("note.json",note)
        row.update(status="verified",expected="A",observed="A",limit="host",
                   evidence=[dict(file="note.json",sha256=sha)])
        return row

    def test_ci_is_not_closure(self):
        result = self.check()
        self.assertFalse(result["ready"])
        self.assertEqual(set(result["remaining"]),set(closure.CONTRACT))
        self.assertEqual(len(result["remaining"]),64)
        self.report.write_text(REPORT+"changed\n")
        self.assertIn("CI",self.check()["remaining"])

    def test_wrong_candidate_and_missing_commitment(self):
        self.spec["build"] = "e"*40
        with self.assertRaises(ValueError):
            self.check()
        self.spec["build"] = BUILD
        del self.spec["items"]["C24"]
        with self.assertRaises(ValueError):
            self.check()

    def test_build_bound_report(self):
        self.save("editor-build.json",dict(build=BUILD,tree="c"*40,report=digest(self.report)))
        self.assertIn("CI",self.check()["remaining"])

    def test_evidence_specific_to_commitment(self):
        item = self.evidence("A01")
        self.assertNotIn("A01",self.check()["remaining"])
        copied = self.spec["items"]["A02"]
        copied.update(item,name=copied["name"])
        self.assertIn("A02",self.check()["remaining"])
        self.report.write_text("changed")
        self.assertIn("A01",self.check()["remaining"])

    def test_note_alone_never_confirms_gameplay(self):
        for key in ("BSD-A","BSD-B","BSD-C","BSD-D","C23","LOAD","RESTORE"):
            item = self.evidence(key)
            with self.subTest(key=key), self.assertRaises((ValueError,KeyError)):
                validate_item(self.root,key,item,BUILD,None)

    def test_no_generic_or_reused_exclusion(self):
        self.spec["items"]["C24"].update(status="excluded",limit="unavailable")
        with self.assertRaises(ValueError):
            self.check()
        record = dict(id="C24",approved=True,approved_by="utilisateur",reference="test only",
                      reason="fixture",quote="C24 excluded",build=BUILD)
        self.assertEqual(self.check({"C24":record})["excluded"],["C24"])
        for field in ("approved","id","build","quote","approved_by"):
            bad = dict(record)
            bad[field] = ""
            self.assertIn("C24",self.check({"C24":bad})["remaining"])


class Endurance(unittest.TestCase):
    def test_restarts_loss_and_time_gaps(self):
        raw = "".join("PERF n=600 p50/p95/p99 driver_ms=0/1/2 gap_ms=16/17/18\n"
                      f"TCP frame={i*600} client=1 dropped=0 coalesced=0 send_errors=0 listen_fd=1\n"
                      for i in range(1,7)).encode()
        memory = dict(samples=[[5*i,13,1,100,120,len(raw)*i//12] for i in range(13)])
        client = dict(sent=[dict(sent_ms=0,ms=4),dict(sent_ms=45000,ms=7)])
        self.assertEqual(profile(raw,memory,client,60)["ack_ms"],7)
        for key,value in ((0,1),(1,15),(2,2),(3,0),(5,0)):
            changed = deepcopy(memory)
            changed["samples"][5][key] = value
            with self.assertRaises(ValueError):
                profile(raw,changed,client,60)
        with self.assertRaises(ValueError):
            profile(raw.replace(b"dropped=0",b"dropped=1"),memory,client,60)
        with self.assertRaises(ValueError):
            profile(raw,memory,client,3600)
