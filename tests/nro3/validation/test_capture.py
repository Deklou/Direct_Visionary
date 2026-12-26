from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest

import campaign as host
from capture import assess, compare, describe, parse, read
from playback import fingerprint, verify_script

BUILD = "a"*40
CONFIG = dict(run="f"*32, build=BUILD, kind=81, motion=37, bones=[22], ticks=60, stride=1)
CASE = dict(install=1, costume=0, control=[1,3], frames={
    "1": {"attacks":0}, "2": {"attacks":1,"bone:22":2}, "3": {"attacks":0}},
    commands=[[0,"ATTACK"]], targets=[dict(kind=81,costume=1,deltas=[3])])
PLAN = dict(mode="live", checks=[CASE], config=CONFIG, project="d"*64)


def trace(plan=PLAN):
    cfg = plan["config"]
    live = plan["mode"] == "live"
    rows = []
    def emit(tick, event, **data):
        seq = len(rows)+1
        rows.append(dict(event=event, client=active, generation=active, tick=tick,
                         time=seq, seq=seq, run=cfg["run"], data=data))

    active = 0
    emit(0, "start", config=cfg, live=live, game="13.0.5", disabled="acmd")
    if live:
        for event in ("received", "prepared", "installed"):
            active = int(event == "installed")
            emit(0,event,client=1,generation=1,partial=False)
    for tick in range(cfg["ticks"]):
        if tick == 1:
            emit(tick,"dispatch",object=7,kind=81,costume=0,motion=37,frame=1,
                 category=0,command="ATTACK",site=123)
        for i in [0,1]:
            hit = tick == 1 and not i
            emit(tick,"fighter",object=7+i,serial=1+i,kind=81,costume=i,status=0,
                 motion=37 if not i and tick < 3 else 12,frame=tick,attacks=int(hit),
                 damage=3 if i and tick >= 2 else 0,parts=[[22,1,2]] if hit else None,
                 locked=False,timer=None,stopped=False,hit=hit,shield=False,air=True,
                 x=0,speed=0,rate=1,whole=0,stall=None,whiff=None)
    if live:
        active = 0
        emit(cfg["ticks"]-1,"restored",client=0,generation=0,partial=False)
    emit(cfg["ticks"],"end",lost=0,samples=cfg["ticks"]*2,cost_ticks=15)
    return rows


def raw(rows):
    header = f"build=nro3-{BUILD}\nNRO2 owner=0x1\nNRO2 published hits/cancels/recovery/spawns=(1,0,0,0)\n"
    return header + "".join("V75 "+json.dumps(row)+"\n" for row in rows)


class Evidence(unittest.TestCase):
    def test_complete_live_and_standalone(self):
        other = dict(PLAN, mode="standalone", config=dict(CONFIG, run="b"*32))
        a = parse(raw(trace()), CONFIG, True)
        b = parse(raw(trace(other)), other["config"], False)
        compare((PLAN,a), (other,b))
        self.assertEqual(describe(a)["actors"][1]["rises"], 1)
        with self.assertRaises(ValueError):
            compare((PLAN,a), (dict(other,project="1"*64),b))
        for rows in (a,b):
            next(r for r in rows if r["event"] == "fighter" and r["tick"] == 1)["data"]["attacks"] = 0
        with self.assertRaisesRegex(ValueError,"F2"):
            compare((PLAN,a), (other,b))

    def test_worker_notices_are_ordered_and_bound_to_the_right_events(self):
        rows = trace()
        rows[0]["data"]["worker_clock"] = True
        rows[1]["data"]["worker_time"] = 2
        rows[2]["data"]["worker_time"] = 2
        parse(raw(rows), CONFIG, True)
        for index, value in [(1,None), (2,1), (2,4), (3,3), (-2,1)]:
            other = deepcopy(rows)
            if value is None:
                del other[index]["data"]["worker_time"]
            else:
                other[index]["data"]["worker_time"] = value
            with self.subTest(index=index, value=value), self.assertRaisesRegex(ValueError,"réseau"):
                parse(raw(other), CONFIG, True)

    def test_first_bad_counter_is_identified_even_if_the_end_is_clean(self):
        cfg = dict(CONFIG, ticks=1200)
        rows = trace(dict(PLAN, config=cfg))
        i = next(i for i, r in enumerate(rows) if r["tick"] == 600)
        rows.insert(i, dict(rows[i], event="checkpoint", data=dict(lost=0,samples=1200,cost_ticks=1)))
        for seq, row in enumerate(rows,1):
            row["seq"] = seq
        parse(raw(rows), cfg, True)
        for key, value, message in [("lost",3,"pertes cumulées 3"), ("samples",1199,"1199 annoncés"),
                                    ("cost_ticks",16,"Temps cumulé")]:
            other = deepcopy(rows)
            other[i]["data"][key] = value
            with self.assertRaisesRegex(ValueError,message):
                parse(raw(other), cfg, True)

    def test_incomplete_or_foreign_session(self):
        for index, field, value in [(0,"run","b"*32),(1,"seq",80), (2,"time",0), (3,"generation",2),
                                    (2,"event","refused"), (-2,"event","installed"), (-1,"tick",59)]:
            rows = trace()
            rows[index][field] = value
            with self.subTest(field=field), self.assertRaises(ValueError):
                parse(raw(rows),CONFIG,True)
        rows = trace()
        rows[-1]["data"]["lost"] = 1
        for bad in [raw(rows),raw(rows[:-1]),raw(rows[1:]),raw(trace()).replace(BUILD,"a"*39+"b",1)]:
            with self.assertRaises(ValueError):
                parse(bad,CONFIG,True)

    def test_no_splicing_or_confusing_shield_with_hit(self):
        for index, key, value in [(4,"serial",3), (6,"command","OTHER"), (7,"frame",0),
                                  (7,"parts",[]), (8,"costume",0), (10,"damage",0)]:
            rows = trace()
            rows[index]["data"][key] = value
            with self.subTest(index=index), self.assertRaises(ValueError):
                assess(rows, PLAN)
        rows = trace()
        rows[7]["data"].update(hit=False,shield=True)
        self.assertFalse(describe(rows)["actors"][0]["hit"])
        self.assertTrue(describe(rows)["actors"][0]["shield"])
        rows[3]["data"]["partial"] = True
        with self.assertRaises(ValueError):
            assess(rows,PLAN)

    def test_only_evidenced_publications(self):
        step = dict(message={"rules":{}}, expect="installed", hold=0)
        plan = dict(PLAN,registered=[],script=dict(repeat=1,sessions=[[step]]))
        log = dict(run=CONFIG["run"],complete=True,sent=[dict(client=1,generation=1,result="installed",
                   active=1,message=fingerprint(step["message"]),sent_ms=0,ms=17)])
        verify_script(plan,trace(),log)
        for key in ["generation","client","active"]:
            wrong = deepcopy(log)
            wrong["sent"][0][key] = 9
            with self.assertRaises(ValueError):
                verify_script(plan,trace(),wrong)
        with self.assertRaises(ValueError):
            verify_script(plan, trace()[:-2], log)

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.out = Path(tmp.name)/"results"
        self.sd = Path(tmp.name)/"portable/sdcard"
        for path in [host.OFF,host.LIVE,host.MODS/"A/plugin.nro"]:
            (self.sd/path).parent.mkdir(parents=True,exist_ok=True)
            (self.sd/path).write_bytes(b"acmd")

    def arm(self):
        spec = self.sd.parent.parent/"scenario.json"
        spec.write_text(json.dumps(dict(filter=dict(ticks=60,motion=37,bones=[22]))))
        return host.prepare(self.sd,self.out,BUILD,"live",spec)

    def test_archive_has_no_authority_after_change(self):
        before = host.inventory(self.sd)
        plan = self.arm()
        (self.sd/host.DIAG).write_text(raw(trace(plan)))
        host.collect(self.out)
        self.assertEqual(host.inventory(self.sd),before)
        self.assertFalse((self.sd/host.ARM).exists())
        self.assertTrue(host.verify(self.out,BUILD)[1])
        with self.assertRaises(ValueError):
            host.verify(self.out,"e"*40)
        (self.out/"diag.txt").write_text("replaced")
        with self.assertRaises(ValueError):
            host.verify(self.out,BUILD)

    def test_foreign_request_preserved(self):
        self.arm()
        path = self.sd/host.ARM
        path.write_text("{}")
        with self.assertRaises(ValueError):
            host.collect(self.out,cancel=True)
        self.assertEqual(read(path),{})

    def test_changed_mod_or_cancel_never_passes(self):
        self.arm()
        (self.sd/host.LIVE).write_bytes(b"changed")
        with self.assertRaises(ValueError):
            host.collect(self.out,cancel=True)
        self.assertEqual((self.sd/host.LIVE).read_bytes(),b"changed")
        with self.assertRaises(ValueError):
            host.verify(self.out)

    def test_refuse_overwrite_and_unsafe_destination(self):
        with self.assertRaises(ValueError):
            host.prepare(self.sd,self.sd/"results",BUILD,"live")
        (self.sd/host.ARM).write_text("{}")
        with self.assertRaises(ValueError):
            self.arm()
        self.assertFalse(self.out.exists())


    def test_interrupted_pilot_can_be_restored_twice(self):
        import pilot
        before = host.inventory(self.sd)
        folder = self.out
        folder.mkdir()
        (folder/"original.nro").write_bytes((self.sd/host.LIVE).read_bytes())
        candidate = folder/"new.nro"
        candidate.write_bytes(b"candidate")
        expected = before[host.LIVE.as_posix()]
        installed = host.digest(candidate)
        host.write_new(folder/"backup.json",dict(sd=str(self.sd),before=before,
                                                 candidate=installed,build=BUILD))
        with self.assertRaises(ValueError):
            pilot.replace_live(self.sd,candidate,"0"*64,installed)
        pilot.replace_live(self.sd,candidate,expected,installed)
        self.assertEqual(host.digest(self.sd/host.LIVE),installed)
        host.prepare(self.sd,folder/"pilot",BUILD,"live")
        pilot.restore(self.sd,folder)
        pilot.restore(self.sd,folder)
        self.assertFalse((self.sd/host.ARM).exists())
        self.assertEqual(before,host.inventory(self.sd))
        self.assertEqual(host.digest(folder/"original.nro"),expected)
        (self.sd/host.LIVE).write_bytes(b"other")
        with self.assertRaises(ValueError):
            pilot.restore(self.sd,folder)
        self.assertEqual((self.sd/host.LIVE).read_bytes(),b"other")

    def test_loopback_protocol_with_fragmented_and_stale_replies(self):
        from unittest.mock import Mock
        from playback import Client, OPEN, CLOSE
        def packet(header, body):
            return OPEN + json.dumps(dict(header=header,body=body)).encode() + CLOSE

        def status(client,revision,active):
            state = dict(requested=active,active=active,revision=revision,rejection=None,restoring=False)
            return packet("Nro2Live",dict(client=client,state=state,installed=[],base_installed=True,
                                         attack_conflicts=[],error=None))
        hello = packet("GiveClientId",dict(GiveClientId=dict(client_id=7,nro3_status_v1=True,
                       training_frames_v1=True,nro3_partial_attacks_v1=True)))
        sock = Mock()
        sock.recv.side_effect = [hello[:21],hello[21:]+status(7,4,0),
                                 status(9,8,1)+status(7,3,1)+status(7,5,1)]
        client = Client(sock,[])
        self.assertEqual(client.confirm(0,"installed",0),0)
        client.send(generation=1,rules={})
        self.assertEqual(client.confirm(1,"installed",0),1)
        self.assertEqual((client.client,client.revision),(7,5))
        self.assertIn(b'"client":7',sock.sendall.call_args.args[0])


    def test_live_without_mod_is_distinct_from_failed_base(self):
        no_mod = raw(trace()).replace("NRO2 published hits/cancels/recovery/spawns=(1,0,0,0)",
                                      "NRO2 Live without autonomous rules")
        self.assertTrue(parse(no_mod,CONFIG,True))
        for bad in ["NRO2 registered ab", "NRO2 refused invalid", "Visionary mod: not applied"]:
            with self.assertRaises(ValueError):
                parse(no_mod+bad+"\n",CONFIG,True)


    def test_driver_gaps_split_segments_not_object_counts(self):
        rows = trace()
        rows.pop(8)  # No target callback during the second visit to the driver.
        for r in rows:
            if r["event"] == "fighter" and r["data"]["object"] == 8 and r["tick"] >= 2:
                r["data"]["serial"] = 3
        for seq,r in enumerate(rows,1):
            r["seq"] = seq
        rows[-1]["data"]["samples"] -= 1
        rows = parse(raw(rows),CONFIG,True)
        report = describe(rows)
        self.assertEqual(len(report["actors"]),2)
        self.assertEqual((report["objects"],report["segments"]),(2,3))
        target = report["actors"][1]
        self.assertEqual((target["segments"],target["gaps"],target["rises"]),(2,1,0))
        with self.assertRaises(ValueError):
            assess(rows,PLAN)

    def test_ordered_damage_inside_one_driver_tick(self):
        rows = trace()
        # A target is sampled both before and after a damage change.
        rows.insert(10,deepcopy(rows[10]))
        rows[10]["data"]["damage"] = 0
        for seq,r in enumerate(rows,1):
            r["seq"] = seq
        rows[-1]["data"]["samples"] += 1
        rows = parse(raw(rows),CONFIG,True)
        target = describe(rows)["actors"][1]
        self.assertEqual((target["rises"],target["extra_samples"]),(1,1))
        self.assertEqual(assess(rows,PLAN)[0][0][1],[[3]])
        for key in ("serial","object"):
            bad = deepcopy(rows)
            bad[11]["data"][key] += 1
            with self.assertRaises(ValueError):
                assess(bad,PLAN)
        rows[10]["data"]["damage"] = 1
        with self.assertRaises(ValueError):
            assess(rows,PLAN)  # Two different increases cannot be collapsed into one.

    def test_driver_advances_before_opponent_callback(self):
        rows = trace()
        for r in rows:
            if r["event"] == "fighter" and r["data"]["object"] == 8:
                r["tick"] += 1
        # The last driver visit ends the capture before another opponent sample.
        rows.pop(-3)
        rows[-1]["data"]["samples"] -= 1
        for seq,r in enumerate(rows,1):
            r["seq"] = seq
        rows = parse(raw(rows),CONFIG,True)
        self.assertEqual(assess(rows,PLAN)[0][0][1],[[3]])
        # A delta observed before the first source sample must not count.
        rows[8]["data"]["damage"] = 3
        rows[5]["data"]["damage"] = 3
        with self.assertRaises(ValueError):
            assess(rows,PLAN)

    def test_successive_objects_do_not_establish_coexistence(self):
        rows = trace()
        self.assertEqual(describe(rows)["paired_live_ticks"],60)
        single = [r for r in rows if r["event"] != "fighter" or
                  r["data"]["object"] == (7 if r["tick"] < 30 else 8)]
        report = describe(single)
        self.assertEqual(report["objects"],2)
        self.assertEqual(report["paired_live_ticks"],0)

    def test_damage_boundaries(self):
        for key in ("serial","generation","client"):
            rows = trace()
            if key == "serial":
                rows[10]["data"]["serial"] = 3
            else:
                rows[10][key] = 2
            self.assertEqual(describe(rows)["actors"][1]["rises"],0)


    def test_inconsistent_target_timing_and_duplicate_source_are_inconclusive(self):
        rows = trace()
        rows[8]["tick"] += 1
        with self.assertRaisesRegex(ValueError, "décalage variable"):
            assess(rows, PLAN)
        rows = trace()
        rows.insert(4, dict(rows[4], data=dict(rows[4]["data"], motion=12)))
        with self.assertRaisesRegex(ValueError, "Source ambiguë"):
            assess(rows, PLAN)

    def test_no_damage_inferred_across_two_visits_to_base(self):
        rows = trace()
        before = dict(rows[8], client=0, generation=0)
        after = dict(rows[10], client=0, generation=0)
        brief = [rows[0], before, rows[3], rows[-2], after]
        self.assertEqual(describe(brief)["actors"][0]["rises"], 0)
