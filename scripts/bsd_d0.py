"""Relecture locale des preuves A à C et inventaire avant D. Aucun déploiement."""
from collections import Counter
from contextlib import redirect_stdout
from copy import deepcopy
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import re


def launcher():
    path=Path(__file__).with_name('bsd_c8.py')
    if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest()!='185501dd79053a2b0aed11f1f2709d5ad009bc862e3da0cd7863c302b0602691':
        raise ValueError('Lecteur C8 différent')
    spec=importlib.util.spec_from_file_location('bsd_c8',path)
    module=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


x=launcher()
c6,c1,a,b,check=x.c6,x.c1,x.a,x.b,x.check


class Archive(x.Rematch):
    def reference(self,c,info,remaining):
        self.base=deepcopy(info)
        self.remaining=remaining.copy()
        result=super().reference(c,info,remaining)
        self.verified=info
        return result


def read_c(c,prev,finish,combat,pause,run):
    files=[f for f in a.STORE.glob('A75_C8_*/C8/conforme.json') if c.read(c.plain(f))['run']==run]
    check(len(files)==1,'Archive C8 absente ou ambiguë')
    work=files[0].parent
    stamp=c.read(files[0])
    case=Archive(prev,finish,combat,pause)
    reports=c6.review_archive(c,work.parent.name,run,case)
    status=x.c5.session_exit(c.plain(work.parent/'suivi.txt').read_text('utf-8-sig'),'C8')
    check(stamp['checker']==c.digest(Path(c1.__file__)) and stamp['info']==case.verified
          and stamp['finish']==c.digest(c.plain(work/'pilot/finish.json'))
          and stamp['reports']==reports and status==f"0x{stamp['exit_code'] & 0xFFFFFFFF:08X}",
          'Bilan, sortie ou empreinte de C8 différents')
    runs=case.verified['runs']+[run]
    check(len(set(runs))==len(runs)==len(case.base['runs'])+9,'Séance C manquante ou répétée')
    return case.base,case.remaining,runs,stamp['finish']


def stored(value):
    return json.loads(json.dumps(value,allow_nan=False))


def archive_b(c,path):
    check(path.parent==a.STORE and re.fullmatch(r'A75_B_[0-9]{8}_[0-9]{6}_[0-9]{6}',path.name),
          'Dossier B étranger')
    return c.plain(path)


def read_pair_member(c,repo,info,remaining,empty,case,mode,previous,reference=None):
    trial=repo/case
    label=case+'_'+mode
    key=dict(version=b.MARIO_CHECKER if case in b.CASES[:2] else b.ZELDA_CHECKER,
             info=info,case=case,mode=mode,project=c.digest(trial/'modproject.json'),
             package=c.digest(trial/'package/plugin.nro'),previous=previous)
    if reference is not None:
        check(label=='B2_live','Reprise non prévue')
        key.update(version=b.PLACEMENT_CHECKER,reference=reference)
    files=[f for f in a.STORE.glob('A75_B_*/'+label+'/conforme.json') if c.read(c.plain(f))['key']==key]
    check(len(files)==1,label+' • dossier absent ou ambigu pour cette version')
    work=files[0].parent
    archive_b(c,work.parent)
    spec=b.scenario(case,mode,empty,c.read(trial/'live.json'),c.read(trial/'package/runtime_rules.json')['id'])
    check(b.seals(a,c,work)==c.read(files[0])['files'] and c.read(work/'scenario.json')==spec,
          label+' • fichiers ou scénario modifiés')
    pair,reports=b.review(a,c,work,trial,case,mode,spec,info,remaining)
    run=pair[0]['config']['run']
    check(c.read(work/'observation.json')==dict(confirmed=True,case=case,mode=mode,run=run,
          witness='shield' if case in b.CASES[:2] else 'fire_effect_and_sound')
          and c.read(work/'mesures.json')['reports']==stored(reports),label+' • observation ou mesures différentes')
    return work,pair,reports


def witness(c,repo,info,remaining,empty,original):
    files=list(a.STORE.glob('A75_B_*/temoin.json'))
    check(len(files)==1,'Témoin visuel absent ou ambigu')
    root=archive_b(c,files[0].parent)
    record=c.read(c.plain(files[0]))
    source=archive_b(c,a.STORE/record['source'])
    # Seule l’empreinte du module utilisé lors de la capture est lue.
    helper=Path(__file__).with_name('bsd_image.py')
    check(c.digest(c.plain(helper))=='8dec43fcd9d61a1ac8835caf568c085cb0b6efd306669fe77c068984b71f90a1',
          'Lecteur des images différent')
    prior,fire,reference=b.witness_source(a,c,repo,info,remaining,empty,source,(helper,))
    check(prior[:2]==original and prior==record['runs'],'Autre paire initiale de Zelda')
    trial=root/'sans-feu'
    work=c.plain(root/'B4_temoin')
    b.check_witness(a,c,repo/'B4',trial)
    manifest=c.read(trial/'package/runtime_rules.json')
    spec=b.scenario('B4','standalone',empty,[],manifest['id'])
    check(c.read(work/'scenario.json')==spec,'Scénario témoin différent')
    (plan,rows),reports=b.review(a,c,work,trial,'B4','standalone',spec,info,remaining)
    run=plan['config']['run']
    check(record==dict(source=source.name,runs=prior,checker=b.engine(a,c),run=run,project=plan['project'],
                       package=c.digest(trial/'package/plugin.nro'))
          and plan['config']==dict(fire[0]['config'],run=run)
          and plan['project']!=fire[0]['project'] and plan['registered']==fire[0]['registered']
          and c.read(work/'mesures.json')['reports']==stored(reports),'Projet ou séance témoin différents')
    b.check_publication(work)
    report,=reports
    stamp=b.visual_stamp(c,work,run,prior)
    stamp.update(build=a.REV,case='B4',role='native_collision_control',revision=manifest['revision'],
                 package=c.digest(work/'package/plugin.nro'),manifest=c.digest(work/'package/runtime_rules.json'),
                 project=plan['project'],fire_project=fire[0]['project'],fire_images=c.digest(source/'B4_standalone/images/images.json'),
                 starts=[b.bowser_start(fire[1],reference),b.bowser_start(rows,report)],
                 charges=[r['targets'][0]['charge'] for r in (reference,report)],
                 same_signature=report['signature']==reference['signature'],travel=[reference['travel'],report['travel']])
    check(c.read(work/'relecture.json')==stored(stamp) and stamp['same_signature'] and stamp['charges']==[0,0],
          'Mesures du témoin différentes')
    check(len(b.checked_frames(c,work))==len(c.read(source/'B4_standalone/images/images.json'))==120,
          'Série d’images incomplète')
    return prior[2:]+[run]


def read_b(c,info,remaining,other):
    repo=b.fixtures(a,c,None,cached_only=True)
    empty=a.a6_spec(c,a.STORE/'A75_Premier')['script']['sessions'][0][0]['message']['rules']
    used,controls,shields=[],[],[]
    for case in b.CASES:
        sessions,reports,paths=[],[],[]
        for mode in b.MODES:
            work,pair,measures=read_pair_member(c,repo,info,remaining,empty,case,mode,used.copy())
            sessions.append(pair)
            reports.append(measures)
            paths.append(str(work))
            used.append(pair[0]['config']['run'])
        c.compare(*sessions)
        if case=='B2':
            control=b.placement_control(sessions,reports)
            check(control,'Écart de placement initial B2 introuvable')
            ref=control['distances'][1]
            work,pair,measures=read_pair_member(c,repo,info,remaining,empty,case,'live',used.copy(),ref)
            check(c.read(c.plain(work.parent/'controle-placement.json'))==dict(control,paths=paths)
                  and abs(b.guard_gap(pair[1],measures[1])-ref)<=.5,'Placement B2 différent')
            controls.append(used[-2])
            used[-2]=pair[0]['config']['run']
            sessions[0],reports[0]=pair,measures
            c.compare(*sessions)
        if case=='B4':
            # Le contrôle de position est relu avec sa réponse négative par prior_visual.
            controls.extend(witness(c,repo,info,remaining,empty,used[-2:]))
        else:
            for live,solo in zip(*reports,strict=True):
                b.matches(live,solo)
        if case in b.CASES[:2]:
            shields.append(reports[0][1]['signature']['reactions'])
        del sessions,pair
    runs=used+controls
    check(len(runs)==len(set(runs))==12 and not set(runs).intersection(other),'Séance B répétée ou absente')
    check(shields==[[1],[1,2]],'Contraste des réactions au bouclier à vérifier')
    return runs


def inventory(c,base_info=None):
    first=c.plain(a.STORE/'A75_Premier')
    backup=c.read(c.plain(first/'backup.json'))
    sd=c.plain(Path(backup['sd']))
    before=backup['before']
    check(backup['build']==a.PREVIOUS and c.PRIORITIES.as_posix() not in before,
          'Référence initiale ou priorités différentes')
    source,base,copy=a.isolated(c,sd)
    a.check_pair(c,first,source,base,copy,sd,before)
    if base_info is not None:
        check(base_info['sd']==str(sd) and base_info['before']==before,'Inventaire différent de C8')
    print('D • Exécutables BSD et inventaires de la copie et de la source conformes à la référence.')
    resources=[]
    for mod in a.targets(c)[1:]:
        data=c.read(c.plain(sd/mod/'runtime_rules.json'))
        files={}
        for name,digest in before.items():
            path=Path(name)
            if path.is_relative_to(mod):
                rel=path.relative_to(mod).as_posix().casefold()
                if rel not in ('plugin.nro','info.toml','runtime_rules.json','config.json'):
                    check(rel not in files,'Deux fichiers indistincts dans un mod')
                    files[rel]=digest
        resources.append(files)
        formats=Counter(Path(s).suffix for s in files)
        summary=', '.join(f'{k} × {v}' for k,v in sorted(formats.items())) or 'aucun'
        print(f"{mod.name} • {len(data.get('files',[]))} fichier(s) déclaré(s), "
              f"{len(data.get('script_groups',[]))} groupe(s) de scripts, autres fichiers sur disque • {summary}")
    left,right=resources
    shared=left.keys() & right.keys()
    print(f'Chemins communs hors métadonnées et plugins • {len(shared)}, dont {sum(left[k]!=right[k] for k in shared)} contenus différents.')
    # Ne lire que les emplacements de données du jeu utilisés par l’éditeur.
    root=a.REPO.parent
    for name in ('mario','link','mariod','marth','kirby'):
        paths=[Path('fighter')/name/'param'/f for f in ('vl.prc','fighter_param.prc')]
        paths.append(Path('effect/fighter')/name/f'ef_{name}.eff')
        found=[]
        for rel in paths:
            path=c.plain(root/rel)
            if path.is_file() and path.stat().st_size:
                found.append(f'{rel.name} {path.stat().st_size} o')
        print(name+' • '+(', '.join(found) or 'aucun fichier ciblé'))
    print('D • Inventaire seul. Compatibilité et chargement en jeu à vérifier.')


def main(prev,finish,combat,pause,run):
    os.environ['GIT_OPTIONAL_LOCKS']='0'
    a.logfile=None
    print('Lecture seule • aucun lancement de Ryujinx ou de Visionary.',flush=True)
    c,_,_=a.load_code()
    c.closed()
    info=None
    failed=[]
    try:
        with redirect_stdout(io.StringIO()):
            info,remaining,runs,end=read_c(c,prev,finish,combat,pause,run)
            check(len(info['runs'])==9,'Neuf captures A attendues')
        print('A et C • neuf captures A et neuf captures C relues. Fin C8 • '+end,flush=True)
    except Exception as exc:
        failed.append('A/C')
        print('A/C • relecture interrompue •',exc)
    if not failed:
        try:
            with redirect_stdout(io.StringIO()):
                ids=read_b(c,info,remaining,runs)
            print(f'B • {len(ids)} captures distinctes. Quatre paires comparées avec les contrôles de placement.')
            print('Bouclier • une puis deux réactions. Zelda • 2 × 120 images vérifiées, réponse négative conservée.')
            print('Les images et le son ne sont pas interprétés automatiquement.')
        except Exception as exc:
            failed.append('B')
            print('B • relecture interrompue •',exc)
    try:
        inventory(c,info)
    except Exception as exc:
        failed.append('inventaire')
        print('D • inventaire interrompu •',exc)
    if failed:
        print('À vérifier • '+', '.join(failed)+'. Envoie le bilan sans relancer.')
        raise SystemExit(1)
    print('Lecture terminée • envoie ce bilan. Aucune séance lancée.')
