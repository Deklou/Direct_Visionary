from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import closure
import groups
import test_capture as sample
from campaign import LIVE, OFF
from capture import digest, read
from closure import check_matrix, template, audit, validate_item
from endurance import profile

BUILD, TREE = "a"*40, "b"*40
PINS = read(check_matrix.HERE / "required.json")
NAMES = sorted({name for names in PINS.values() for name in names})
REPORT = "".join(f"test {name} ... ok\n" for name in NAMES + [closure.LATE_ACK])
MATRIX = closure.MATRIX.read_text(encoding="utf-8")


class Groups(unittest.TestCase):
    """Les traces élémentaires ci-dessous viennent après la lecture d'une capture."""
    def trial(self, action, ids=()):
        self.rows = []
        self.kind,self.motion = action
        plan = dict(mode="live",script=True,checks=[1],registered=ids,before={LIVE.as_posix():"a"},
                    config=dict(kind=self.kind,motion=self.motion,stride=1,bones=list(range(5))))
        self.trials.append((plan,self.rows))
        return plan

    def emit(self,event="fighter",client=1,generation=1,tick=None,time=0,**data):
        i = len(self.rows)+1
        if event == "fighter":
            defaults = dict(kind=self.kind,motion=self.motion,object=0,serial=1,costume=0,status=0,
                            air=False,frame=0,attacks=0,locked=False,timer=None,hit=False,stopped=False)
            data = {**defaults,**data}
        self.rows.append(dict(event=event,client=client,generation=generation,data=data,
                              seq=i,tick=i if tick is None else tick,time=time))

    def omit_each(self,key):
        groups.verify_group(key,self.trials)
        for i in range(len(self.trials)):
            with self.subTest(case=i), self.assertRaises(ValueError):
                groups.verify_group(key,self.trials[:i]+self.trials[i+1:])

    def test_orders_conflict_and_rejection_are_distinct(self):
        self.trials = []
        for action in (groups.PLANT,groups.MARTH):
            self.trial(action)
            self.emit("installed",partial=True)
            self.emit()
        self.trial(groups.CAPE)
        self.emit("refused")
        self.rows[-1]["data"] = dict(client=1,generation=2)
        self.emit()
        for order in ["A","AB","BA","ABC","BA"]:
            plan = self.trial(groups.KIRBY,list(order))
            self.emit(attacks=1)
        plan["before"][groups.PRIORITIES.as_posix()] = "b"
        self.omit_each("BSD-A")
        self.rows[-1]["data"]["attacks"] = 0
        with self.assertRaises(ValueError):
            groups.verify_group("BSD-A",self.trials)

    def test_interruptions_need_each_observation(self):
        self.trials = []
        self.trial(groups.CAPE)
        for client in (1,2):
            self.emit(client=client,stall=[0,-.08,-.04,-.04])
        self.trial(groups.PLANT)
        for n in (1,2):
            self.emit("installed",generation=n)
            for f,m in [(3,n),(4,n+1)]:
                self.emit(frame=f,generation=m,parts=[[i,i,2 if i>=m-1 and i<2 else 0] for i in range(5)])
        self.emit("installed",generation=3)
        self.trial(groups.PLANT)
        for hit in [True,False]:
            self.emit(frame=11.000096,whiff=[True,True,hit])
        self.trial(groups.MARIO)
        for n in range(1,4):
            self.emit(frame=33,generation=n)
            self.emit("installed",generation=n+1)
            self.emit(frame=34,generation=n+1)
        self.trial(groups.JUMP)
        self.emit(tick=1,locked=True,air=True)
        self.emit(tick=1,locked=True,air=True,object=1,costume=1)
        self.trial(groups.PLANT)
        self.emit(status=0x18,motion=0)
        self.emit(locked=True)
        self.emit(status=groups.DEAD,motion=0)
        self.emit(status=groups.REBIRTH,motion=0,serial=2)
        self.emit(attacks=1,serial=2)
        self.trial(groups.PLANT)
        self.emit(kind=0,object=1,stopped=True)
        for c,g in ((1,1),(1,2),(0,0)):
            self.emit(client=c,generation=g,hit=True,frame=8)
        self.emit(kind=0,object=1,stopped=True)
        self.trial(groups.JUMP)
        for obj in [1,0]:
            for timer in range(8,0,-1):
                self.emit(time=(1-obj)*groups.CLOCK,object=obj,costume=1,locked=True,timer=timer)
        self.trial(groups.PLANT)
        self.emit(tick=1,time=1)
        self.emit(tick=2,time=6*groups.CLOCK)
        for event in ["received","prepared","restored","installed"]:
            self.emit(event,tick=2,client=2 if event=="installed" else 0)
            self.rows[-1]["data"] = dict(client=2,generation=1,worker_time=10)
        self.omit_each("BSD-C")
        self.rows[3]["data"]["worker_time"] = self.rows[1]["time"]
        with self.assertRaisesRegex(ValueError,"pause"):
            groups.verify_group("BSD-C",self.trials)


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

    def evidence(self,key,source=None,**changes):
        row = self.spec["items"][key]
        source = source or self.report
        tests = closure.report_tests(key,PINS) if key in PINS or key in closure.GUARANTEE_TESTS else []
        note = dict(build=BUILD,tree=TREE,id=key,outcome="confirmed",source=source.name,
                    expected=row["name"],observed="A",limit="host",source_sha256=digest(source),
                    witness=" • ".join(tests) or "B")
        note.update(changes)
        name = key+".json"
        row.update(status="verified",expected=note["expected"],observed=note["observed"],limit=note["limit"],
                   evidence=[dict(file=name,sha256=self.save(name,note))])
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
        self.assertEqual(self.check()["waiting"]["A01"],["C13","C20"])
        copied = self.spec["items"]["A02"]
        copied.update(item,name=copied["name"])
        self.assertIn("A02",self.check()["remaining"])
        self.report.write_text("changed")
        self.assertIn("A01",self.check()["remaining"])

    def test_sealed_unrelated_source_and_substituted_tests(self):
        icon = self.root/"icon.txt"
        icon.write_text("32 x 32")
        keys = [k for k in closure.CONTRACT if k.startswith("A")] + list(closure.GUARANTEE_TESTS)
        self.assertEqual(len(keys),30)
        for key in keys:
            self.evidence(key)
        good = self.check()
        self.assertFalse(good["rejected"])
        self.assertEqual(good["waiting"],{k:list(v) for k,v in closure.OBSERVATIONS.items()})
        self.assertEqual(set(good["verified"]),set(keys)-set(good["waiting"]))
        self.assertEqual(set(good["verified"]),{"A07","A08","A11","A12","A13","A16","A17",
                                                "A19","A21","A22","A23","G06"})
        for source,fields in ((icon,{}),(self.report,dict(witness="texture::unrelated")),
                              (self.report,dict(expected="icon")),(self.report,dict(tree="c"*40))):
            for key in keys:
                self.evidence(key, source, **fields)
            self.assertEqual(set(self.check()["rejected"]),set(keys))

    def test_missing_late_confirmation_and_excluded_observation(self):
        self.spec["items"]["C13"].update(status="excluded",limit="unavailable")
        record = dict(id="C13",approved=True,approved_by="utilisateur",reference="test only",
                      reason="fixture",quote="C13 excluded",build=BUILD)
        self.report.write_text(REPORT.replace(f"test {closure.LATE_ACK} ... ok\n",""))
        self.save("editor-build.json",dict(build=BUILD,tree=TREE,report=digest(self.report)))
        self.evidence("G09")
        self.evidence("G02")
        result = self.check({"C13":record})
        self.assertEqual(result["rejected"],["G09"])
        self.assertEqual(result["waiting"],{"G02":["C13"]})

    def test_refusal_needs_the_previous_installation_in_play(self):
        active = dict(client=1,generation=3)
        refused = dict(active,event="refused",data=dict(client=1,generation=4))
        observed = dict(active,event="fighter")
        self.assertTrue(closure.rejection_preserves_active([refused,observed]))
        for rows in ([refused],[dict(refused,client=0),observed],
                     [refused,dict(observed,generation=4)],
                     [refused,dict(observed,client=2),observed]):
            self.assertFalse(closure.rejection_preserves_active(rows))

    def test_history_does_not_change_the_candidate_even_on_the_same_tree(self):
        self.evidence("A07")
        self.evidence("A08",witness="other::test")
        self.check()
        current = dict(build="7"*40,tree=TREE,remaining={"A07":"missing","A08":"missing"},
                       ready=False,verified=[],excluded=[])
        original = deepcopy(current)
        files = {"coverage.md":MATRIX,"required.json":json.dumps(PINS)}

        def revision(action,*args):
            if action == "rev-parse":
                self.assertEqual(args,("--verify",BUILD+"^{tree}"))
                return TREE
            self.assertEqual(action,"show")
            self.assertTrue(args[0].startswith(BUILD+":tests/nro3/"))
            return files[args[0].rsplit("/",1)[1]]

        with patch.object(closure,"git",revision):
            closure.history(current,[self.root])
            self.assertEqual(current["review"],{"A07":[BUILD]})
            self.assertTrue(current["history"][BUILD]["same_tree"])
            self.assertEqual(current["history"][BUILD]["rejected"],["A08"])
            self.assertEqual({k:current[k] for k in original},original)
            with self.assertRaises(ValueError):
                closure.history(current,[self.root,self.root])
            current["tree"] = "9"*40
            for path,limited in (("tests/nro3/validation/closure.py",True),
                                 ("tests/nro3/validation/closure.py\nsrc/lib.rs",False)):
                def changed(action,*args):
                    return path if action == "diff" else revision(action,*args)
                with patch.object(closure,"git",changed):
                    closure.history(current,[self.root])
                self.assertEqual(current["history"][BUILD]["validation_only"],limited)
                self.assertFalse(current["history"][BUILD]["same_tree"])
            self.report.write_text("changed")
            with self.assertRaises(ValueError):
                closure.history(current,[self.root])

    def test_note_alone_never_confirms_gameplay(self):
        for key in ("BSD-A","BSD-B","BSD-C","BSD-D","C23","LOAD","RESTORE"):
            item = self.evidence(key)
            with self.subTest(key=key), self.assertRaises((ValueError,KeyError)):
                validate_item(self.root,key,item,BUILD,None)

    def pilot(self, name, moved=False):
        work = self.root/name
        work.mkdir()
        backup = work/("sauvegarde/"+LIVE.name if moved else "original.nro")
        backup.parent.mkdir(exist_ok=True)
        backup.write_bytes(b"old plugin")
        before = {OFF.as_posix():"1"*64,LIVE.as_posix():digest(backup)}
        mounted = {**before,LIVE.as_posix():"3"*64}
        log = dict(before=before,sd="copy",build=BUILD)
        ack = dict(before=before,after=before)
        if moved:
            mod = backup.parent/"example"
            mod.mkdir()
            (mod/"data").write_bytes(b"mod")
            before["ultimate/mods/example/data"] = digest(mod/"data")
            log["files"] = {LIVE.name:{".":digest(backup)},"example":{".":None,"data":digest(mod/"data")}}
            journal = self.save(work/"intent.json",log)
            ack["intent"] = journal
        else:
            journal = self.save(work/"backup.json",dict(log,candidate="3"*64))
            ack.update(build=BUILD,backups_kept=True)
        plan = dict(sample.PLAN,project=None,sd="copy",before=mounted,previous=None,registered=[],
                    script=None,config=dict(sample.CONFIG,run=name*32))
        p = self.save(work/"plan.json",plan)
        self.save(work/"start.json",dict(plan=p))
        diag = sample.raw(sample.trace(plan)).encode()
        (work/"diag.txt").write_bytes(diag)
        source = self.root/(name+".txt")
        source.write_bytes(diag)
        finish = self.save(work/"finish.json",dict(removed=True,cancelled=False,after=mounted,plan=p,
                                                    diag=digest(source),extra={}))
        record = dict(run=name*32,finish=finish,journal=journal,restored=self.save(work/"restored.json",ack))
        self.save("returns.json",dict(build=BUILD,sessions={name:record}))
        self.evidence("C02",source)["runs"] = [name]
        self.evidence("RESTORE",self.root/"returns.json",before=before,after=before,
                      backups_kept=True)["runs"] = [name]
        return work

    def test_original_backup_and_moved_mod_are_checked_on_disk(self):
        for name,moved in [("a",False),("b",True)]:
            work = self.pilot(name,moved)
            self.assertEqual(self.check()["verified"],["C02","RESTORE"])
            backup = work/("sauvegarde/example/data" if moved else "original.nro")
            backup.write_bytes(b"other")
            self.assertEqual(self.check()["rejected"],["RESTORE"])

    def test_restoration_matches_all_retained_runs_and_no_other(self):
        self.pilot("a")
        self.pilot("b")
        item = self.spec["items"]["C02"]
        item["runs"] = ["a","b"]
        # A second note for the first session must point to its own journal.
        original = read(self.root/"C02.json")
        note = dict(original,source="a.txt",source_sha256=digest(self.root/"a.txt"))
        item["evidence"].append(dict(file="a.json",sha256=self.save("a.json",note)))
        self.assertEqual(self.check()["rejected"],["RESTORE"])
        item["evidence"][1]["sha256"] = self.save("a.json",original)
        self.assertIn("C02",self.check()["rejected"])

    def test_resealed_unrelated_restore_and_wrong_session(self):
        self.pilot("c")
        inv = {"menu.txt":digest(self.report)}
        self.evidence("RESTORE",before=inv,after=inv,backups_kept=True)["runs"] = ["c"]
        self.assertEqual(self.check()["rejected"],["RESTORE"])
        work = self.pilot("d")
        before = read(work/"backup.json")["before"]
        proof = read(self.root/"returns.json")
        for field in ("run","finish","journal","restored"):
            bad = deepcopy(proof)
            bad["sessions"]["d"][field] = "0"*len(bad["sessions"]["d"][field])
            self.save("returns.json",bad)
            self.evidence("RESTORE",self.root/"returns.json",backups_kept=True,
                          before=before,after=before)["runs"] = ["d"]
            self.assertEqual(self.check()["rejected"],["RESTORE"])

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
