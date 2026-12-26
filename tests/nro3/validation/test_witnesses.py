from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest

from capture import digest, parse
from campaign import PLUGINS, PRIORITIES
from closure import template, validate_item
import test_capture as sample
import witnesses as w

BUILD, TREE = sample.BUILD, "b"*40
BAD = (KeyError, ValueError, TypeError, IndexError, AttributeError, OSError)


def actor(event, seq, client=1, **data):
    return dict(seq=seq,time=seq*19_200_000,client=client,generation=int(bool(client)),event=event,data=data)


class Witnesses(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.root.joinpath("editor-build.json").write_text(json.dumps(dict(build=BUILD,tree=TREE)))
        self.plan = dict(sample.PLAN,registered=[],before={})
        self.rows = parse(sample.raw(sample.trace()),sample.CONFIG,True)
        self.source = self.root/"report.txt"
        self.source.write_text("test texture::unrelated ... ok\n")

    def verify(self,key,sources=None,names=None,session=None):
        row = template(BUILD)["items"][key]
        row.update(status="verified",expected="A",observed="A",limit="test",
                   runs=names if names is not None else ["fixture"])
        for i,path in enumerate(sources or [self.source]):
            note = dict(build=BUILD,id=key,outcome="confirmed",source=path.name,expected="A",
                        observed="A",source_sha256=digest(path),witness="B")
            text = self.root/f"note-{i}.json"
            text.write_text(json.dumps(note))
            row["evidence"].append(dict(file=text.name,sha256=digest(text)))
        validate_item(self.root,key,row,BUILD,session or (lambda _: (self.plan,self.rows)))

    def test_one_unrelated_capture_rejected_per_item(self):
        for key in ("G07","G08","G10","G11","C08","C14","C21","C24",
                    "C04","C19","C22","BSD-A","LOAD","RESTORE"):
            with self.subTest(key=key),self.assertRaises(BAD):
                self.verify(key)

    def test_exact_host_tests_and_tree(self):
        title = f"Tests sur copie temporaire {BUILD} {TREE}\n"
        for key,tests in w.HOST.items():
            body = "".join(f"test {test} ... ok\n" for test in tests)
            self.source.write_text(title+body)
            self.verify(key,names=[])
            for test in tests:
                line = f"test {test} ... ok\n"
                for variant in ["",line*2,line.replace("ok\n","FAILED\n"),line.replace("ok\n","ignored\n"),
                                "test texture::"+test+" ... ok\n"]:
                    self.source.write_text(title+body.replace(line,variant))
                    with self.subTest(key=key,test=test,variant=variant),self.assertRaises(ValueError):
                        self.verify(key,names=[])
            for header in (title.replace(BUILD,"9"*40),title.replace(TREE,"1"*40),title*2,title+"variante\n"):
                self.source.write_text(header+body)
                with self.assertRaises(ValueError):
                    self.verify(key,names=[])

    def write_client(self, name, log):
        folder = self.root/name
        folder.mkdir(exist_ok=True)
        client = folder/"client.json"
        client.write_text(json.dumps(log))
        ref = self.root/(name+".json")
        ref.write_bytes(client.read_bytes())
        return ref

    def test_oversize_or_disconnect_is_not_silence(self):
        clock = 19_200_000
        marker = "NRO2 Live timeout or oversized frame"
        raw = "NRO2 Live applied 1/1\n"+marker+"\nNRO2 Live restored base\n"
        log = dict(run=self.plan["config"]["run"],idle=dict(installed=4,restored=6,
                   client=1,bytes_sent=0,open_until_eof=True,elapsed_ms=20_020))
        self.rows = [actor("start",1,0),actor("received",2,0),actor("prepared",3,0),
                     actor("installed",4,partial=False),actor("fighter",5),
                     actor("restored",6,0),actor("fighter",7,0)]
        self.rows[1]["data"].update(client=1,generation=1)
        for t in self.rows[3:]:
            t["time"] += 19*clock
        proof = self.write_client("fixture",log)
        (self.root/"fixture/diag.txt").write_text(raw)
        self.verify("G07",[proof])
        for bad in (raw.replace(marker,""),raw+marker,raw.replace(marker,"client disconnected\n"+marker)):
            with self.assertRaises(ValueError):
                w.silence(self.rows,log,bad)
        for field,val in [("elapsed_ms",19999),("bytes_sent",42),("open_until_eof",False),("client",2)]:
            broken = deepcopy(log)
            broken["idle"][field] = val
            with self.assertRaises(ValueError):
                w.silence(self.rows,broken,raw)
        self.rows[5]["time"] = self.rows[1]["time"]+19*clock
        with self.assertRaises(ValueError):
            w.silence(self.rows,log,raw)

    def test_editor_restarts_need_the_interruption_and_the_same_project(self):
        self.rows = [actor("start",1,0)]
        opens = []
        for n in (1,2):
            start=len(self.rows)
            self.rows.extend([actor("received",start+1,0),actor("prepared",start+2,0),
                              actor("installed",start+3,n,partial=False),
                              actor("fighter",start+4,n),actor("restored",start+5,0),
                              actor("fighter",start+6,0)])
            for i in [start,start+1]:
                self.rows[i]["data"].update(client=n,generation=1)
            opens.append(dict(start=start,cue=start+4,restored=start+5,after=start+6,
                              game=99,pid=n,forced=n==1,exit=int(n==1),project=self.plan["project"],
                              sha="7"*64,port=7878,peer="127.0.0.1:12345"))
        log=dict(run=self.plan["config"]["run"],opens=opens)
        self.verify("C21",[self.write_client("fixture",log)])
        for field,val in [("exit",0),("pid",2),("forced",False),("project","a"*64),("game",8),("sha","f"*64)]:
            changed=deepcopy(log)
            changed["opens"][0][field]=val
            with self.assertRaises(ValueError):
                w.reopen(self.plan,self.rows,changed)
        log["opens"].pop()
        with self.assertRaises(ValueError):
            w.reopen(self.plan,self.rows,log)

    def test_overlay_without_reopen_or_with_repeated_hit_is_blocked(self):
        ident="f"*32
        self.plan.update(registered=[ident])
        meta = dict(id=ident,sidecar=ident,installed_id=ident,project=self.plan["project"],
                    deltas=[3.],commands=[["ATTACK",10]])
        self.rows=[]
        ops=[]
        for n in [1,2]:
            start=len(self.rows)+1
            self.rows.extend([actor("installed",start,n,partial=False),
                              actor("fighter",start+1,n,serial=70,object=2,damage=0.),
                              actor("dispatch",start+2,n,object=1,command="ATTACK",site=10),
                              actor("fighter",start+3,n,serial=70,object=2,damage=3.)])
            ops.append(dict(replace=ident if n==2 else None,target=70,installed=start,
                            end=start+3,client=n,generation=1))
        log=dict(run=self.plan["config"]["run"],comparison=ops,reopened=meta)
        self.verify("C08",[self.write_client("fixture",log)])
        for field,val in (("id","a"*32),("sidecar","b"*32),("project",None),("deltas",[9.])):
            bad=deepcopy(log)
            bad["reopened"][field]=val
            with self.assertRaises(ValueError):
                w.replacement(self.plan,self.rows,bad)
        self.rows.append(self.rows[-2])
        ops[1]["end"]+=1
        with self.assertRaises(ValueError):
            w.replacement(self.plan,self.rows,log)

    def test_foreign_or_missing_start_logs(self):
        self.plan["before"]={(PLUGINS/k).as_posix():"2"*64 for k in w.THIRD_PARTY}
        ref=self.root/"fixture.log"
        logs=[f"[PluginManager] Running `main` for /{k}\n" for k in w.THIRD_PARTY]
        ref.write_text("".join(logs))
        self.verify("C24",[ref])
        for k in range(len(logs)):
            ref.write_text("".join(logs[:k]+logs[k+1:]))
            with self.assertRaises(ValueError):
                self.verify("C24",[ref])
        ref.write_text("".join(logs))
        ref.rename(self.root/"unrelated.log")
        with self.assertRaises(ValueError):
            self.verify("C24",[self.root/"unrelated.log"])

    def test_priority_must_survive_again_with_same_inventory_and_result(self):
        key=PRIORITIES.as_posix()
        trials={}
        refs=[]
        for n in ["1","2"]:
            p=deepcopy(self.plan)
            self.root.joinpath(n).mkdir()
            prio = self.root/n/"priorite.json"
            prio.write_text(json.dumps({"slot":"1"*32}))
            diag = self.root/n/"diag.txt"
            diag.write_text('NRO2 choice damage selected=Some("' + '1'*32 + '")\n')
            p.update(before={key:digest(prio),"a.nro":"f"*64},registered=["1"*32,"2"*32])
            p["config"]=dict(p["config"],run=n*32)
            rows=[actor("fighter",1,0,serial=9,damage=0),actor("fighter",2,0,serial=9,damage=3.6)]
            trials[n]=p,rows
            refs.append(self.write_client(n,dict(run=n*32,priority=dict(sha=digest(prio),applied="1"*32,
                                                 expected_delta=3.6,key="slot",target=9))))
        def verify():
            self.verify("C22",refs,["1","2"],trials.__getitem__)
        verify()
        p["before"]["a.nro"]="c"*64
        with self.assertRaises(ValueError): verify()
        p["before"]["a.nro"]="f"*64
        rows[-1]["data"]["damage"]=12.
        with self.assertRaises(ValueError): verify()
        rows[-1]["data"]["damage"]=3.6
        original = diag.read_text()
        diag.write_text(original.replace("1"*32,"2"*32))
        with self.assertRaises(ValueError): verify()
        diag.write_text(original)
        prio.write_text("{}")
        with self.assertRaises(ValueError): verify()
        prio.write_text(json.dumps({"slot":"1"*32}))
        del p["before"][key]
        with self.assertRaises(ValueError): verify()

    def test_native_reference_needs_more_than_one_image(self):
        media=self.root/"recording.mp4"
        media.write_bytes(b"\x00\x00\x00\x18ftypisom")
        point=dict(source=media.name,sha256=digest(media),index=15,tick=5,frame=10.0)
        ref=dict(game="13.0.5",visionary=False,move="attack_dash",reviewer="test",expected_rate=1,
                 samples=[point,dict(point,index=20,tick=10,frame=15.0)])
        def verify():
            self.source.write_text(json.dumps(ref))
            self.verify("C01",names=[])
        verify()
        for field,value in (("visionary",True),("expected_rate",1.3),("samples",[point]),
                            ("samples",[point,dict(point,tick=10,frame=15.0)])):
            saved=ref[field]
            ref[field]=value
            with self.assertRaises(ValueError):
                verify()
            ref[field]=saved
        for data in (b"\x89PNG\r\n\x1a\n", b"texte sans rapport"):
            media.write_bytes(data)
            for record in ref["samples"]:
                record.update(sha256=digest(media))
            with self.assertRaises(ValueError):
                verify()
        media.write_bytes(b"another")
        with self.assertRaises(ValueError):
            verify()

    def test_three_mods_do_not_prove_independence_on_their_own(self):
        sessions={}
        for i,ids in enumerate((["A","B"],["B","A"],["B","A","C"]),1):
            p=dict(self.plan,registered=ids,config=dict(self.plan["config"],run=str(i)*32))
            sessions[str(i)]=(p,self.rows)
        def verify():
            self.verify("C04",names=list(sessions),session=sessions.__getitem__)
        with self.assertRaises(ValueError):
            verify()
        title=f"Tests sur copie temporaire {BUILD} {TREE}\n"
        self.source.write_text(title+"test hors_jeu_c04_trois_contributions_exactes ... ok\n")
        verify()
        del sessions["3"]
        with self.assertRaises(ValueError):
            verify()

    def test_mixed_scenario_needs_a_trait_and_native_transition_under_the_conflict(self):
        self.plan["registered"] = ["a"*32,"b"*32]
        self.rows[3]["data"]["partial"] = True
        self.rows[6]["data"]["status"] = 9
        self.rows[7]["data"]["status"] = 9
        expected = dict(trait=["marth","weight","Float(23)"],cancel=[81,37,"Jump",9])
        log=dict(run=self.plan["config"]["run"],expected=expected)
        src = self.write_client("fixture",log)
        diag = self.root/"fixture/diag.txt"
        parts=["V75 "+json.dumps(row) for row in self.rows]
        parts.insert(5,"CANCEL target=Jump kind=81 status=0 motion=0x25 frame=0.5 air=true native=true after=9 queue=0")
        parts.insert(3,"TRAITS marth weight +0x4: Float(22) -> Float(23)")
        raw="\n".join(parts)
        def verify(text):
            diag.write_text(text)
            self.verify("C07",[src])
        verify(raw)
        for old,new in (("native=true","native=false"),("after=9","after=20"),("marth","other"),
                        ("Float(23)","Float(22)"),("Jump","Grab"),("kind=81","kind=0")):
            with self.assertRaises(ValueError):
                verify(raw.replace(old,new))
        self.rows[3]["data"]["partial"]=False
        with self.assertRaises(ValueError):
            verify(raw)

    def test_only_the_last_prepared_update_can_be_installed(self):
        def event(name, generation, client=1):
            row = actor(name, 0, client if name == "installed" else 0)
            row["data"].update(client=client, generation=generation)
            if name == "installed":
                row["generation"] = generation
            return row

        def prepare(n):
            return [event("received", n), event("prepared", n)]

        def publish(n):
            return event("installed", n)

        first = prepare(1) + [publish(1)]
        changes = prepare(2) + prepare(3)
        latest = prepare(4) + [publish(4)]
        self.assertEqual(w.editor_updates(first + changes + [publish(3)] + latest, 1), [(2, 3)])
        self.assertEqual(w.editor_updates(first + prepare(3) + [publish(3)] + latest, 1), [])
        for bad in (changes + [publish(2)], changes, prepare(2) + [publish(3)],
                    prepare(2) + [publish(2), publish(2)], prepare(1) + [publish(1)],
                    [event("received", 2)], [event("prepared", 2)], [event("received", 2, 7)],
                    [event("received", 2), event("prepared", 2, 7)], [publish(3)]):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                w.editor_updates(first + bad, 1)

    def test_editor_reopens_after_intermediate_preparation(self):
        rows = [actor("start", 1, 0)]
        opens = []
        for n in (1, 2):
            start = len(rows)
            active = (0, 0)
            for gen in ([1, 2, 3, 4] if n == 1 else [1, 3, 4, 5]):
                for ev in ("received", "prepared"):
                    row = actor(ev, len(rows)+1, active[0])
                    row.update(generation=active[1], data=dict(client=n, generation=gen))
                    rows.append(row)
                if gen == 2:
                    continue
                active = (n, gen)
                row = actor("installed", len(rows)+1, n, partial=False)
                row.update(generation=gen)
                rows.append(row)
            cue = len(rows)+1
            rows.extend([dict(actor("fighter", cue, n), generation=active[1]),
                         actor("restored", cue+1, 0), actor("fighter", cue+2, 0)])
            opens.append(dict(start=start, cue=cue, restored=cue+1, after=cue+2, client=n,
                              game=99, pid=n, forced=n==1, exit=int(n==1), project=self.plan["project"],
                              sha="7"*64, port=7878, peer="127.0.0.1:12345"))
        log = dict(opens=opens)
        w.reopen(self.plan, rows, log)
        for pos, change in [(7, dict(event="fighter")), (8, dict(generation=2)), (8, dict(event="fighter")),
                            (4, dict(data=dict(client=2, generation=2))),
                            (opens[0]["restored"], dict(client=1)), (-2, dict(event="fighter")),
                            (-1, dict(event="received"))]:
            altered = deepcopy(rows)
            altered[pos].update(change)
            with self.subTest(pos=pos), self.assertRaises(ValueError):
                w.reopen(self.plan, altered, log)
        for key, value in (("forced", True), ("client", 1)):
            altered = deepcopy(log)
            altered["opens"][1][key] = value
            with self.subTest(field=key), self.assertRaises(ValueError):
                w.reopen(self.plan, rows, altered)
        with self.assertRaises(ValueError):
            w.reopen(self.plan, rows + [actor("received", len(rows)+1, 0)], log)

    def test_queued_cancel_needs_actual_transition_on_the_next_tick(self):
        expected = dict(trait=["packun", "weight", "Float(23)"], cancel=[81, 37, "Shield", 27])
        self.rows[3]["data"]["partial"] = True
        self.rows[4]["data"].update(frame=15., status=47)
        self.rows[7]["data"]["status"] = 27
        decision = ("CANCEL target=Shield kind=81 status=47 motion=0x25 frame=15.00 air=true "
                    "native=true term=true granted=true after=47 queue=27")

        def verify(rows, rule=decision):
            text = ["V75 "+json.dumps(row) for row in rows]
            text.insert(5, rule)
            text.insert(3, "TRAITS packun weight +0x4: Float(22) -> Float(23)")
            w.mixed(rows, "\n".join(text), expected)

        verify(self.rows)
        for old, new in (("after=47", "after=20"), ("queue=27", "queue=0"), ("term=true", "term=false"),
                         ("granted=true","granted=false"), ("air=true","air=false"),
                         ("frame=15.00","frame=15.25"), ("native=true","native=false"),
                         ("queue=27","queue=0 queue=27")):
            with self.subTest(rule=old), self.assertRaises(ValueError):
                verify(self.rows, decision.replace(old, new))
        for change in (dict(serial=9), dict(status=47), dict(costume=1), dict(kind=0), dict(object=42)):
            rows = deepcopy(self.rows)
            rows[7]["data"].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                verify(rows)
        for change in (dict(tick=2), dict(generation=3), dict(client=2)):
            rows = deepcopy(self.rows)
            rows[7].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                verify(rows)
