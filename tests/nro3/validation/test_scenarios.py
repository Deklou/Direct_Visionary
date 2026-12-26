"""Synthetic archives. No emulator, editor, real projects or installation paths."""
import json
from pathlib import PureWindowsPath
import unittest
from unittest.mock import patch

import campaign
import parity
import scenarios as sc
import test_closure
from capture import digest
from playback import fingerprint

BUILD = test_closure.BUILD
A, B = "a"*32, "b"*32


def save(path, data):
    path.write_text(json.dumps(data),encoding="utf-8")
    return digest(path)


def rule(action, **kw):
    return dict(fighter_kind=action[0],motion=action[1],costume_slots=[0],**kw)


class Run:
    def __init__(self, root, number, action):
        self.path = root / str(number)
        self.path.mkdir()
        self.tick = self.gen = 0
        self.rows, self.steps, self.extra = [], [], []
        self.before = {campaign.LIVE.as_posix():"c"*64}
        self.config = dict(kind=action[0],motion=action[1],bones=[],ticks=540,stride=1,
                           run=str(number)*32,build=BUILD)
        self.project = {"name":"demo"}
        self.plan = dict(config=self.config,before=self.before,registered=[],partial=False,
                         mode="live",script=dict(repeat=1,sessions=[self.steps]),checks=[],previous=None)
        self.log = dict(run=self.config["run"],complete=True,sent=[])
        self.emit("start",config=self.config,game="13.0.5",disabled="acmd",live=True)

    def mod(self, identity, hits, **fields):
        self.plan["registered"].append(identity)
        prefix = "ultimate/mods/" + identity + "/"
        package = dict(id=identity,rules=dict(game_version="13.0.5",hitbox_rules_scoped=hits),**fields)
        self.before[prefix+"runtime_rules.json"] = save(self.path/(identity+".json"),package)
        self.before[prefix+"plugin.nro"] = "e"*64
        return prefix

    def emit(self, event, **data):
        seq = len(self.rows)+1
        self.rows.append(dict(tick=self.tick,event=event,seq=seq,time=seq,run=self.log["run"],
                              client=int(bool(self.gen)),generation=self.gen,data=data))
        return seq

    def install(self, hits, partial=False, **kwargs):
        n = self.gen+1
        for event in ("received","prepared","installed"):
            if event == "installed":
                self.gen = n
            self.emit(event,client=1,generation=n,partial=partial and event=="installed")
        msg = dict(rules=dict(hitbox_rules_scoped=hits),partial_attacks_v1=True,**kwargs)
        result = "partial" if partial else "installed"
        self.steps.append(dict(message=msg,expect=result,hold=30))
        entry = dict(client=1,generation=n,active=n,sent_ms=n,ms=1,result=result)
        self.log["sent"].append(entry)
        return entry

    def fighter(self, frame, cpu=False, **kwargs):
        d = dict(object=int(cpu),serial=1+int(cpu),kind=0 if cpu else self.config["kind"],costume=0,
                 frame=frame,motion=0 if cpu else self.config["motion"],status=0,air=False,attacks=0,
                 damage=0,rate=1,hit=False,shield=False,stopped=False,timer=None,locked=False,x=0,
                 speed=0,parts=None)
        self.tick += int(not cpu)
        return self.emit("fighter",**dict(d,**kwargs))

    def command(self, name, frame, cat=0):
        self.tick += 1
        self.emit("dispatch",object=0,costume=0,kind=self.config["kind"],motion=self.config["motion"],
                  site=1,category=cat,command=name,frame=frame)
        self.tick -= 1

    def archive(self):
        for step,entry in zip(self.steps,self.log["sent"]):
            entry["message"] = fingerprint(step["message"])
        if self.gen:
            self.gen = 0
            self.emit("restored",client=0,generation=0,partial=False)
            self.tick = 540
            self.emit("end",lost=0,cost_ticks=1,samples=sum(r["event"]=="fighter" for r in self.rows))
        self.plan["project"] = save(self.path/"modproject.json",self.project)
        sha = save(self.path/"plan.json",self.plan)
        save(self.path/"start.json",dict(plan=sha))
        client = save(self.path/"client.json",self.log)
        header = ["build=nro3-"+BUILD, "NRO2 owner=test"]
        header.extend("NRO2 registered "+x for x in self.plan["registered"])
        header.append("NRO2 published hits/cancels/recovery/spawns=(0, 0, 8, 0)"
                      if self.plan["registered"] else "NRO2 Live without autonomous rules")
        text = header+self.extra+["V75 "+json.dumps(r) for r in self.rows]
        diag = self.path/"diag.txt"
        diag.write_text("\n".join(text)+"\n",encoding="utf-8")
        return save(self.path/"finish.json",dict(after=self.before,removed=True,cancelled=False,
                    plan=sha,diag=digest(diag),extra={"client.json":client}))


class Scenarios(unittest.TestCase):
    def setUp(self):
        fixture = test_closure.Closure()
        self.addCleanup(fixture.doCleanups)
        fixture.setUp()
        self.root, self.fixture = fixture.root, fixture

    def check(self, key, runs, foreign=False):
        proofs = []
        for r in runs:
            r.archive()
            source = self.root/(r.path.name + ".txt")
            expected = "observation.json" if key == "BSD-B" else "client.json"
            source.write_bytes((r.path/("diag.txt" if foreign else expected)).read_bytes())
            proof = key+r.path.name+".json"
            sha = save(self.root/proof,dict(build=BUILD,id=key,outcome="confirmed",source=source.name,
                       expected="A",observed="B",source_sha256=digest(source),witness="test"))
            proofs.append(dict(file=proof,sha256=sha))
        self.fixture.spec["items"][key].update(status="verified",expected="A",observed="B",
                       limit="synthetic",evidence=proofs,runs=[r.path.name for r in runs])
        return self.fixture.check()["remaining"]

    def accept(self,key,*runs):
        errors = self.check(key,runs)
        self.assertNotIn(key,errors,errors.get(key))

    def reject(self,key,*runs,foreign=False):
        self.assertIn(key,self.check(key,runs,foreign))

    def test_unrelated_live_even_with_valid_seals_and_linked_sources(self):
        runs = [Run(self.root,i,sc.KIRBY) for i in (1,2)]
        for r in runs:
            r.install([])
            r.fighter(0)
            r.archive()
            campaign.verify(r.path,BUILD)
        for key in sorted(sc.SCENARIOS):
            with self.subTest(key=key):
                self.reject(key,*runs[:2 if key in {"BSD-D","C05","C10"} else 1])

    def conflict(self, action, installed=()):
        r = Run(self.root,1,action)
        r.mod(A,installed)
        r.mod(B,[])
        r.plan["partial"] = True
        group = dict(fighter_kind=18,motion=sc.CAPE[1],reason="ambiguous",ids=[0],slots=list(range(8)))
        r.log["conflict"] = group
        r.extra.append("NRO3 Live partial 1/2 · first conflict "+json.dumps(group))
        return r

    def test_inherited_speed_requires_matching_progression(self):
        installed = [rule(sc.MARTH,category=29,inject=dict(frame=f,command="MotionModule::set_rate",
                     args=[dict(v=v)])) for f,v in [(1,1.2),(11,1.),(20,1.3),(31,1.)]]
        r = self.conflict(sc.MARTH,installed)
        for n in (1,2,3):
            entry = r.install([rule(sc.CAPE)] if n==2 else [],n==2)
            frame, rate = 0, 1
            for threshold,next_rate in [(1,1.2),(11,1.),(20,1.3),(31,1.),(34,1.)]:
                while frame < threshold:
                    entry["observed_seq"] = r.fighter(frame,rate=rate)
                    frame += rate
                if threshold != 34:
                    r.command("MotionModule::set_rate",frame,29)
                    rate = next_rate
        self.accept("C09",r)
        self.reject("C09",r,foreign=True)
        r.rows[8]["data"]["frame"] += .25
        self.reject("C09",r)

    def test_plant_contrast_under_matching_conflict(self):
        r = self.conflict(sc.PLANT)
        bones = r.config["bones"] = list(range(10,15))
        for n in (1,2,3):
            r.install([rule(sc.CAPE),rule(sc.PLANT)] if n==2 else [],n==2)
            frames = {}
            for f in range(2,13):
                state = 2 if (6 if n==2 else 7) <= f <= 9 else 0
                mask = int(4<=f<=11 if n==2 else 7<=f<=9)
                r.fighter(f-1,attacks=mask,parts=[[b,b,state] for b in bones])
                frames[str(f)] = dict(attacks=mask,**{f"bone:{b}":state for b in bones})
            r.plan["checks"].append(dict(install=n,costume=0,control=[2],frames=frames))
        self.accept("C13",r)
        r.log["conflict"]["ids"] = [1]
        self.reject("C13",r)
        r.log["conflict"]["ids"] = [0]
        del r.plan["checks"][1]["frames"]["6"]["bone:10"]
        self.reject("C13",r)


    def marios(self):
        runs = []
        for n in (1,2):
            r = Run(self.root,n,sc.MARIO)
            runs.append(r)
            hits = [dict(id=i,active_start=15,active_end=21,damage=4) for i in [0,1]]
            hits.append(dict(id=0,part=0,transition="continue" if n==1 else "new_hit",
                             active_start=22,active_end=30,damage=2))
            bank = dict(edits=dict(acmd=dict(attack_s4_s=dict(hitboxes=hits))))
            r.project = dict(version=25,fighters=dict(mario=dict(scoped_acmd=[bank])))
            clear = "ATTACK_CLEAR_ID"
            cmds = [(21,"ATTACK_PHASE",0),(21,clear,1)] if n==1 else [
                (21,clear,0),(21,clear,1),(21,"ATTACK_NEW",0)]
            cmds.append((30,clear,0))
            rules = [rule(sc.MARIO,overrides=dict(damage=4),hitbox_id=i) for i in (0,1)]
            for f,name,i in cmds:
                cmd = dict(frame=f,command=name,args=[dict(v=x) for x in (i,0,0,2)])
                rules.append(rule(sc.MARIO,inject=cmd))
            r.install(rules)
            for f in range(13,31):
                for at,name,_ in cmds:
                    if f == at:
                        r.command(name,f+.0001,37 if name==clear else 0)
                r.fighter(f+.0001,attacks=3 if 14<=f<=20 else int(21<=f<30),hit=f>14)
                r.fighter(f,cpu=True,costume=1,damage=4*int(f>=15)+2*int(f>=22 and n==2))
                r.fighter(f,cpu=True,object=2,serial=3,costume=2,damage=2*int(f>=22))
        return runs

    def test_mario_id_part_and_commands_on_one_fighter(self):
        runs = self.marios()
        r = runs[-1]
        hits = r.project["fighters"]["mario"]["scoped_acmd"][0]["edits"]["acmd"]["attack_s4_s"]["hitboxes"]
        self.accept("C10",*runs)
        self.reject("C10",*runs[::-1])
        hits[-1]["part"] = 1
        self.reject("C10",*runs)
        hits[-1]["part"] = 0
        for row in r.rows:
            if row["data"].get("damage")==6:
                row["data"]["damage"] = 4
        self.reject("C10",*runs)
        for row in r.rows:
            if row["data"].get("object")==1 and row["data"]["frame"]>=22:
                row["data"]["damage"] = 6
        self.accept("C10",*runs)
        next(x for x in r.rows if x["event"]=="dispatch")["data"]["object"] = 99
        self.reject("C10",*runs)

    def test_mario_accepts_fixed_callback_offset_only(self):
        runs = self.marios()
        targets = [row for row in runs[0].rows if row["event"]=="fighter" and row["data"]["costume"]]
        for row in targets:
            row["tick"] += 1
        runs[0].tick += 1
        self.accept("C10",*runs)
        targets[0]["tick"] -= 1
        self.reject("C10",*runs)
        targets[0]["tick"] += 1
        self.accept("C10",*runs)

    def pairs(self):
        runs = self.marios()
        for n,r in enumerate(runs,1):
            guard = len(r.rows)+1
            for f in range(13,31):
                contact = f == 14 or (n == 2 and f == 21)
                r.fighter(f,motion=parity.GUARD_DAMAGE,stopped=contact)
                r.fighter(f,cpu=True,motion=sc.MARIO[1],costume=1,stopped=contact,shield=contact)
            r.attempts = [[5,guard-1],[guard,len(r.rows)]]
        for n,step in [(3,4),(4,8)]:
            r = Run(self.root,n,parity.ZELDA)
            runs.append(r)
            r.project = dict(rehit=step)
            hits = [rule(parity.ZELDA,overrides=dict(ground_or_air=step)) for _ in range(12)]
            hits += [rule(parity.ZELDA,overrides=dict(sound_attr=8,collision_attr=parity.FIRE)) for _ in range(4)]
            r.install(hits)
            damage = 0
            for f in range(7):
                r.fighter(f)
            for f in range(8,36):
                if f in [*range(9,24,step),*range(25,33,step),34]:
                    damage += 2.4 if f<25 else .96 if f<34 else 6
                mask = 63 if 9<=f<=23 or 25<=f<=32 else 15 if f==34 else 0
                r.fighter(f-1,attacks=mask,hit=f>=9)
                r.fighter(f,cpu=True,kind=15,damage=damage)
            r.attempts = [[12,r.fighter(35)]]
        pairs = []
        for i,r in enumerate(runs,1):
            first,mask = (14,3) if i<3 else (8,63)
            r.plan["checks"] = [dict(install=1,costume=0,control=[first],
                                     frames={str(first):dict(attacks=0),str(first+1):dict(attacks=mask)})]
            solo = Run(self.root,i+4,sc.move(r.config))
            solo.rows[0]["data"]["live"] = False
            del solo.before[campaign.LIVE.as_posix()]
            solo.plan.update(mode="standalone",script=None,checks=r.plan["checks"])
            solo.project = r.project
            solo.mod(str(i)*32,r.steps[0]["message"]["rules"][sc.HITS])
            for event in r.rows[4:]:
                solo.tick = event["tick"]
                solo.emit(event["event"],**event["data"])
            solo.tick = 540
            solo.emit("end",lost=0,cost_ticks=1,samples=sum(t["event"]=="fighter" for t in solo.rows))
            for entry,offset in [(r,0),(solo,3)]:
                pairs.append(entry)
                save(entry.path/"gestes.json",dict(run=entry.config["run"],key=[int(not offset)]*2,
                     attempts=[[a-offset,b-offset] for a,b in r.attempts]))
                save(entry.path/"observation.json",dict(run=entry.config["run"],confirmed=True,
                     case=f"B{i}",mode=entry.plan["mode"],witness="shield" if i<3 else "fire_effect_and_sound"))
        return pairs

    def test_parity_requires_four_distinct_pairs_and_actual_observations(self):
        pairs = self.pairs()
        self.accept("BSD-B",*pairs)
        self.reject("BSD-B",*pairs[:2])
        self.reject("BSD-B",*pairs,foreign=True)
        self.reject("BSD-B",*(pairs[2:4]+pairs[:2]+pairs[4:]))
        for value,meaning in [(None,"incertaine"),(False,"négative")]:
            path = pairs[-1].path/"observation.json"
            answer = campaign.read(path)
            save(path,{**answer,"confirmed":value})
            self.assertIn(meaning,self.check("BSD-B",pairs)["BSD-B"])
            save(path,answer)
        for i in [1,6,7]:
            path = pairs[i].path/"observation.json"
            answer = campaign.read(path)
            for field,value in (("confirmed",False),("run","f"*32),("case","B0")):
                save(path,{**answer,field:value})
                self.reject("BSD-B",*pairs)
            save(path,answer)
        pairs[-1].rows[-3]["data"]["damage"] += 1
        self.reject("BSD-B",*pairs)
        pairs[-1].rows[-3]["data"]["damage"] -= 1
        self.accept("BSD-B",*pairs)
        bowser = [x["data"] for x in pairs[-1].rows if x["event"]=="fighter" and x["data"]["kind"]==15]
        for data in bowser:
            data["damage"] *= 1+.4/60
        self.reject("BSD-B",*pairs)
        for data in bowser:
            data["damage"] /= 1+.4/60
        self.accept("BSD-B",*pairs)
        for row in pairs[0].rows:
            row["data"]["shield"] = False
        self.reject("BSD-B",*pairs)

    @staticmethod
    def strike(**fields):
        return rule(sc.KIRBY,func="ATTACK",suppress=False,frame_start=8.5,frame_end=9.499999046325684,
                    hitbox_id=0,overrides=dict(source_attack=[10,46,117,0,35],**fields))

    @staticmethod
    def gesture(r, entry, speed=1, late=1, amount=0, stops=3, suppress=False, baseline=0, split=False):
        r.fighter(1,motion=0x62DD02058,air=True,status=11)
        entry["first"] = len(r.rows)+1
        f = 0
        while f < 15.01:
            hold = stops if f==9 and amount else 1
            for i in range(hold):
                impact = split and f == 9 and i == 0
                r.fighter(f+i/hold,air=True,hit=bool(amount and f>=9 and not impact),
                          attacks=int(f >= (11 if suppress else 9)))
                if impact:
                    r.fighter(f,cpu=True,damage=baseline)
                r.fighter(f,cpu=True,damage=baseline+(amount if f>=9 else 0),stopped=hold>1)
            f = round(f+(speed if f<7.99 else late),6)
            if abs(f-8)<.001:
                f = 8
        entry["stop"] = r.fighter(0,motion=2)

    def test_kirby_target_can_be_measured_twice_on_the_impact_tick(self):
        r = Run(self.root,1,sc.KIRBY)
        entry = r.install([])
        self.gesture(r,entry,amount=3.6,split=True)
        def verify():
            return sc.kirby(r.rows,entry,1,1,damage=0)
        self.assertEqual(verify()[1:],(3,3))
        target = [x for x in r.rows if x["event"]=="fighter" and x["data"]["kind"]==0]
        before,after = target[9:11]
        self.assertEqual(before["tick"],after["tick"])
        for sample,field,value in ((before,"stopped",True),(after,"stopped",False),
                                   (before,"damage",.5),(after,"serial",55),(after,"damage",0),
                                   (target[11],"stopped",False),(target[-1],"damage",7.2)):
            with self.subTest(field=field,value=value),patch.dict(sample["data"],{field:value}):
                with self.assertRaises(ValueError):
                    verify()
        after["tick"] += 1
        with self.assertRaises(ValueError):
            verify()

    def test_same_field_neighbour_suppression_native_and_temporary_replacement(self):
        def rate(v,start=-.5):
            return rule(sc.KIRBY,category=9,frame_start=start,overrides=dict(motion_rate=v))

        r = Run(self.root,1,sc.KIRBY)
        r.mod(A,[rate(1),self.strike(damage=3)],scripts="")
        self.gesture(r,r.install([]))
        removal = dict(self.strike(),suppress=True)
        self.gesture(r,r.install([rate(2,7.5),removal]),late=.5,suppress=True)
        self.gesture(r,r.install([rate(.5)]),speed=2)
        combined = [rate(.75),self.strike(size=35)]
        native = [self.strike(size=35,damage=None,hitlag=2)]
        self.gesture(r,r.install(combined),speed=4/3,amount=3.6,split=True)
        self.gesture(r,r.install(native),amount=12,stops=5,baseline=3.6,split=True)
        self.gesture(r,r.install([self.strike(size=35)],replace=A),speed=4/3,amount=12,baseline=15.6)
        r.install(combined)
        r.install(native)
        for key in ("C11","C12","C15","C16","C17"):
            with self.subTest(key=key):
                self.accept(key,r)
        r.steps[5]["message"]["replace"] = B
        self.reject("C15",r)
        r.steps[5]["message"]["replace"] = A
        report = self.root/"editor-tests.txt"
        report.write_text("test unrelated ... ok")
        self.reject("C15",r)
        report.write_text(test_closure.REPORT)
        del native[0]["overrides"]["damage"]
        self.reject("C17",r)
        native[0]["overrides"]["damage"] = None
        removal["suppress"] = False
        self.reject("C16",r)
        removal["suppress"] = True
        first = r.log["sent"][2]["first"]
        r.rows[first+1]["data"]["frame"] += .25
        self.reject("C11",r)
        r.rows[first+1]["data"]["frame"] -= .25
        combined[1]["overrides"]["size"] = 0
        self.reject("C12",r)

    def test_priority_and_removal_require_the_same_packages_and_different_damage(self):
        runs = []
        for n in (1,2):
            r = Run(self.root,n,sc.KIRBY)
            runs.append(r)
            r.mod(B,[self.strike(damage=6,size=35)])
            rule_a = self.strike(damage=3)
            r.mod(A,[rule_a])
            site = ["6:52517807511:attack:0",0,"ATTACK",8.5,rule_a["frame_end"],[10,46,117,0,35],"damage"]
            if n==1:
                key = json.dumps([site,{A:3,B:6}])
                r.before[campaign.PRIORITIES.as_posix()] = save(r.path/"priorite.json",{key:A})
            choice = f'Some("{A}")' if n==1 else "None"
            r.extra.append(f"NRO2 choice ID 0 · c00 · 8.5 · damage {A} {B} selected={choice}")
            self.gesture(r,r.install([]),amount=3.6 if n==1 else 12,split=True)
        with patch.object(sc, "MODS", PureWindowsPath("ultimate/mods")):
            self.accept("C05",*runs)
        self.reject("C05",*runs[::-1])
        targets = [row["data"] for row in r.rows if row["event"]=="fighter" and row["data"]["kind"]==0]
        for data in targets:
            data["damage"] += 4
        self.reject("C05",*runs)
        for data in targets:
            data["damage"] -= 4
        r.extra[0] = runs[0].extra[0]
        self.reject("C05",*runs)
        r.extra[0] = r.extra[0].split(" selected=")[0]+" selected=None"
        r.before["ultimate/mods/other/plugin.nro"] = "b"*64
        self.reject("C05",*runs)

    def test_two_boots_compare_projectile_and_costume_with_then_without_hybrid(self):
        runs = []
        for n in (1,2):
            r = Run(self.root,n,sc.FIRE)
            runs.append(r)
            if n==1:
                resource = "fighter/mario/param/vl.prc"
                prefix = r.mod(A,[],scripts="f"*64,files={resource:"6"*64})
                r.before[prefix+resource] = "6"*64
            r.install([])
            for t in range(166):
                timer = 12-t if n==1 and 4<=t<=11 else None
                motion = sc.FIRE[1] if 25<=t<=48 else 2
                if t<14:
                    motion = 0x62DD02058 if n==2 or t<3 else 51563581894 if t<12 else 21396250380
                seq = r.fighter(t-25 if 25<=t<=48 else t,costume=1,status=11 if t<14 else 0,
                                air=t<14,timer=timer,locked=n==1 and 1<=t<=14,motion=motion)
                if t in (0,25,165):
                    r.log[{0:"jump",25:"shot",165:"last"}[t]] = seq
                r.fighter(t,cpu=True,damage=6 if t>=66 and n==2 else 0,x=46)
            r.log["gap"] = 46
            console = r.path/"console-ryujinx.log"
            console.write_text("boot "+str(n)+"\n[skyline_main] text: 0x10\n"
                               "[PluginManager] Running `main` for /plugins/lib_effect_viewer.nro\n")
            files = {"pilot/finish.json":r.archive(),"console-ryujinx.log":digest(console),
                     "observation.json":save(r.path/"observation.json",dict(run=r.log["run"],toward=True,menu=True))}
            session = dict(index=n-1,files=files,run=r.log["run"],exit=0,d1="a"*64)
            save(r.path/"session.json",session)
        self.accept("BSD-D",*runs)
        self.reject("BSD-D",*runs[::-1])
        for index,t,change in ((0,0,{"locked":True}),(0,1,{"locked":False}),(0,12,{"locked":False}),
                               (0,15,{"locked":True}),(0,6,{"timer":None}),(0,5,{"timer":8}),
                               (0,7,{"motion":21396250380}),(0,14,{"timer":1}),
                               (1,5,{"locked":True}),(1,8,{"timer":2}),(1,14,{"locked":True})):
            test = runs[index]
            row = test.rows[test.log["jump"]-1+2*t]
            with self.subTest(index=index,t=t,change=change),patch.dict(row["data"],change):
                with self.assertRaises(ValueError):
                    sc.fireball(test.rows,test.log,index==0)
        for seq,change in ((r.log["jump"]+1,{"locked":True}), (r.log["shot"]-1,{"x":30}),
                           (r.log["shot"]+83,{"damage":5.1})):
            with self.subTest(seq=seq),patch.dict(r.rows[seq-1]["data"],change):
                with self.assertRaises(ValueError):
                    sc.fireball(r.rows,r.log,False)
        files["observation.json"] = save(r.path/"observation.json",dict(run=r.log["run"],toward=True,menu=False))
        save(r.path/"session.json",session)
        self.reject("BSD-D",*runs)
