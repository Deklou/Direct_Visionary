"""C21. Deux ouvertures du vrai éditeur dans un même entraînement, sur la copie BSD."""
from datetime import datetime
import hashlib
import importlib.util
import os
from pathlib import Path
import queue
import re
import shutil
import subprocess
import sys
import threading
import time
import traceback


def previous():
    path=Path(__file__).with_name('bsd_d2_flash.py')
    if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest()!='ebe9819e9b1d835da5067550d8f5b123b6662b7af1a20c7736d448fb3d4ea06e':
        raise ValueError('Lecteur D2F différent')
    spec=importlib.util.spec_from_file_location('bsd_d2_flash',path)
    mod=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


flash=previous()
a,d1,d2,check=flash.a,flash.d1,flash.d2,flash.check
a.STAGE='C21'  # L’éditeur réel est le seul client du Live et du journal Skyline.
SETUP=('Mario J1, Mario CPU immobile, costumes 1 et 2. Terrain d’entraînement à 1x, menu fermé. '
       'Ne fais aucun coup. Visionary va s’ouvrir tout seul.')


def reference(c,digest):
    check(re.fullmatch('[a-f0-9]{64}',digest),'Empreinte D2F invalide')
    found=[f for f in a.STORE.glob('A75_D2F_*/bilan.json') if c.digest(c.plain(f))==digest]
    check(len(found)==1,'Bilan D2F absent ou ambigu')
    root=found[0].parent
    report=c.read(found[0])
    info,previous=flash.reference(c,report['d2'])
    new,work=root/'export',root/'tir'
    d1.staged(c,new,info,True)
    check(d1.seal(c,new,info)==c.read(new/'dossier.json'),'Archive du paquet corrigé différente')
    flash.verify_delta(c,info['work'],new,flash.original(c,info['work']))
    candidate=dict(info,work=new,package=a.contents(c,new/'package'),dossier=c.digest(new/'dossier.json'))
    spec=d2.scenario(c,candidate,True)
    spec['filter']['ticks']=3600
    spec['script']['sessions'][0][0]['hold']=45
    log,entries=flash.verify(c,work,candidate,spec)
    check(report==dict(build=a.REV,reader=c.digest(Path(flash.__file__)),camera=flash.CAMERA,
          run=log['run'],d2=report['d2'],original=info['dossier'],corrected=candidate['dossier'],
          live=info['candidate'],plugin=candidate['package']['plugin.nro'],files=d2.seal(c,work),
          images=log['images'],count=len(entries),flash=True,exit=0)
          and log['run'] not in {r['run'] for r in previous['reports']}
          and c.read(work/'observation.json')==dict(run=log['run'],visible=True,images=log['images']),
          'Observation ou empreintes D2F différentes')
    a.record('D2 et flash relus • aucun rejeu. Live '+info['candidate'])
    return info


def build(c,root):
    a.show('C21 • Éditeur','Vérification de la compilation Windows. Laisse les applications fermées.')
    target=c.plain(a.REPO/'target')
    binary=c.plain(target/'release/visionary.exe')
    check(not os.environ.get('CARGO_BUILD_TARGET'),'Cible Cargo personnalisée')
    d1.execute(['cargo','+stable','build','--release','--locked','--bin','visionary','--target-dir',str(target)],
               a.REPO,root/'compilation.log')
    a.load_code()
    image=c.plain(binary)
    with image.open('rb') as stream:
        check(stream.read(2)==b'MZ','Exécutable Windows invalide')
    sha=c.digest(image)
    a.record('Éditeur vérifié • '+a.REV[:12]+' • '+sha)
    return image,sha


def sockets():
    tool=Path(os.environ['SystemRoot'])/'System32/netstat.exe'
    output=subprocess.check_output([str(tool),'-ano','-p','TCP'],stdin=subprocess.DEVNULL,
                                   timeout=6,creationflags=subprocess.CREATE_NO_WINDOW)
    return [f for f in map(str.split,output.decode('ascii','replace').splitlines()) if len(f)==5 and f[0]=='TCP']


def owners(rows,port):
    return {r[4] for r in rows if r[1] in (f'0.0.0.0:{port}',f'127.0.0.1:{port}') and r[2]=='0.0.0.0:0'}


def startup(raw,port):
    lines=raw.splitlines()
    errors=[s for s in lines if s.startswith('SRV ') and (
        re.search(r' (?:rc|errno)=(?!0\b)-?\d+',s) or ' -> -' in s or
        s.startswith(('SRV listen :','SRV recreating','SRV listener recovery','SRV handshake failed')))]
    check(not errors and 'PORT ALREADY BOUND' not in raw,
          'Échec réseau dans le diagnostic • '+str(errors[:2]))
    ready=[i for i,s in enumerate(lines) if s.startswith(f'SRV listening on :{port} ')]
    check(len(ready)<=1,'Plusieurs démarrages du serveur')
    return ready[0] if ready else None


def wait_server(trace,port,index):
    # Le premier relevé peut précéder Listen de plusieurs secondes. Aucune connexion de sondage.
    game=trace.process
    a.show(f'{index}/2 • Démarrage du Live','Reste en entraînement, sans pause. Visionary va s’ouvrir seul.')
    began=time.monotonic()
    stable=0
    missing=[]
    last=None
    while time.monotonic()-began<20:
        rows=trace.read()
        check(not trace.done and game.poll() is None,'La capture a fini avant l’ouverture de Visionary')
        check(not any(r['event'] in ('received','prepared','installed','refused','restored') for r in rows),
              'Publication inattendue avant l’ouverture de Visionary')
        table=sockets()
        missing=[]
        for endpoint in (port,6969):
            ids=owners(table,endpoint)
            check(not ids or ids=={str(game.pid)},f'Port {endpoint} occupé par un autre processus • arrêt')
            if not ids:
                missing.append(endpoint)
        if missing!=last:
            a.record(f'{index}/2 • Live {port} '+('absent' if port in missing else 'en écoute')+
                     ' • Skyline 6969 '+('absent' if 6969 in missing else 'en écoute'))
            last=missing
        # Le journal Skyline peut ne plus écouter une fois son premier client parti.
        # Le Live garde son propre serveur et sa connexion est contrôlée dans les deux sens.
        stable=0 if port in missing or (index==1 and 6969 in missing) else stable+1
        if stable==2:
            check(game.poll() is None,'Copie fermée')
            elapsed=round(time.monotonic()-began,2)
            a.record(f'{index}/2 • Live vérifié sur la copie • attente {elapsed} s.')
            return elapsed,6969 not in missing
        time.sleep(.25)
    # Ne pas masquer le résultat Windows par une déconnexion précédente.
    raise TimeoutError(f'{index}/2 • Écoute non stabilisée en 20 s • ports absents au dernier contrôle {missing}')


def paired(rows,port,game,editor):
    remote=f'127.0.0.1:{port}'
    peers={r[1] for r in rows if r[2]==remote and r[4]==str(editor) and r[1].startswith('127.0.0.1:')}
    return [r[2] for r in rows if r[1]==remote and r[2] in peers and r[4]==str(game)]


def scenario():
    return dict(filter=dict(kind=0,motion=d2.FIRE,bones=[],ticks=7200,stride=1),checks=[],registered=[])


class Trace(d2.Trace):
    tick=0
    done=False

    def read(self):
        rows=self.poll()
        if rows:
            self.tick=rows[-1]['tick']
            self.done=rows[-1]['event']=='end'
        return rows

    def finish(self):
        last=None
        while not self.done:
            self.read()
            pct=100*self.tick//self.config['ticks']
            if pct//10!=last and not self.done:
                last=pct//10
                a.show(f'Fin de capture • {pct} %','Laisse Smash tourner en entraînement, sans pause.')
            check(time.monotonic()<self.deadline,'Fin de capture manquante')
            time.sleep(.25)


def one(c,trace,sd,image,sha,root,index):
    port=a.port_of(sd)
    check(0<port<65536 and port!=6969 and c.digest(image)==sha,'Port ou éditeur différent')
    game=trace.process
    elapsed,skyline=wait_server(trace,port,index)
    check(game.poll() is None and not trace.done,'Séance déjà terminée')
    env={k:v for k,v in os.environ.items() if not k.upper().startswith('VISIONARY_')}
    env.update(VISIONARY_SD_DIR=str(sd),VISIONARY_PLUGIN_ADDR=f'127.0.0.1:{port}',
               VISIONARY_SKYLINE_LOGGER='1',VISIONARY_SKIP_AUTO_DEPLOY='1',
               VISIONARY_CACHE_DIR=str(root/'cache'))
    title=f'{index}/2 • Ouverture de Visionary'
    a.show(title,'Ne charge aucun projet. Attends le signal vert avant de fermer Visionary.')
    start=trace.seq
    with (root/f'editeur-{index}.log').open('xb') as log:
        proc=subprocess.Popen([str(image),'--no-auto-deploy'],cwd=a.REPO,env=env,
                              stdin=subprocess.DEVNULL,stdout=log,stderr=subprocess.STDOUT)
        try:
            installed=restored=peer=cue=None
            while time.monotonic()<trace.deadline:
                for row in trace.read():
                    event=row['event']
                    if event=='installed':
                        check(not restored and not row['data']['partial'],'Installation tardive ou partielle')
                        installed=row
                    if event=='restored':
                        check(cue and not restored,'Déconnexion inattendue de Visionary')
                        restored=row
                    check(event not in ('refused','end'),'Refus Live ou fin de capture avant la fermeture')
                if installed and not peer:
                    links=paired(sockets(),port,game.pid,proc.pid)
                    if len(links)==1:
                        peer=links[0]
                if peer and not cue and trace.tick>=installed['tick']+60:
                    check(proc.poll() is None,'Fermeture de Visionary avant le signal')
                    cue=trace.seq
                    a.show(f'{index}/2 • Ouvre Status dans Visionary',
                        'Regarde si « Last confirmed Live update » apparaît. Puis ferme uniquement Visionary, même si la ligne manque. Garde Smash ouvert.',d2.GREEN)
                if proc.poll() is not None:
                    check(proc.returncode==0 and cue,'Visionary fermé avant le signal ou en erreur')
                    if restored and trace.tick>=restored['tick']+45:
                        return dict(pid=proc.pid,game=game.pid,peer=peer,port=port,wait_s=elapsed,skyline=skyline,
                                    sha=sha,exit=proc.returncode,
                                    start=start,cue=cue,restored=restored['seq'],after=trace.seq)
                time.sleep(.12)
            raise TimeoutError('Relance non terminée')
        finally:
            if proc.poll() is None:
                a.show('Ferme Visionary','Ferme uniquement Visionary. Attends ensuite la consigne pour Ryujinx.','#ffc891')
                proc.wait()


def guide(image,sha):
    def play(c,p,out,trace,sd):
        trace.deadline=time.monotonic()+300
        opens=[]
        for i in (1,2):
            entry=one(c,trace,sd,image,sha,out.parent,i)
            opens.append(entry)
            c.write_new(out.parent/f'ouverture-{i}.json',entry)
            a.record(f'{i}/2 • Éditeur fermé normalement. Retour à la base observé.')
        c.write_new(out/'client.json',dict(run=trace.config['run'],opens=opens))
        a.show('Deux ouvertures enregistrées','Laisse le jeu tourner sans pause. Garde Visionary fermé.')
    return play


def analyse(rows,opens,sha):
    check(len(opens)==2 and len({e['pid'] for e in opens})==2 and len({e['game'] for e in opens})==1,
          'Deux processus éditeur pour le même Ryujinx non établis')
    events=[r for r in rows if r['event'] in ('installed','refused','restored','superseded')]
    check([r['seq'] for r in events if r['event']=='restored']==[e['restored'] for e in opens]
          and all(r['event'] in ('installed','restored') and not r['data']['partial'] for r in events),
          'Déconnexion supplémentaire ou publication incomplète')
    reports=[]
    previous=0
    for i,entry in enumerate(opens,1):
        start,cue,end,after=(entry[k] for k in ('start','cue','restored','after'))
        check(previous<=start<cue<end<after<=len(rows) and entry['exit']==0 and entry['sha']==sha
              and entry['pid']!=entry['game'] and re.fullmatch(r'127\.0\.0\.1:[0-9]+',entry['peer'])
              and 0<entry['port']<65536,'Chronologie ou processus différent')
        span=rows[start:end-1]
        installed=[d2.key(r) for r in span if r['event']=='installed']
        check(installed and installed[0][1]==1 and len({k[0] for k in installed})==1
              and d2.key(rows[cue-1])==installed[-1] and d2.key(rows[start-1])==(0,0)
              and all([d2.key(r['data']) for r in span if r['event']==ev]==installed
                      for ev in ('received','prepared')),'Cycle Live incomplet ou client étranger')
        for part,key in ((rows[start:cue],installed[-1]),(rows[end:after],(0,0))):
            players=[r for r in part if r['event']=='fighter' and d2.key(r)==key]
            check({(r['data']['kind'],r['data']['costume']) for r in players}=={(0,0),(0,1)}
                  and len({r['data']['object'] for r in players})==2
                  and players[-1]['tick']-players[0]['tick']>=30,
                  'Les deux Mario ne sont pas suivis pendant la publication ou après le retour')
        reports.append(dict(client=installed[-1][0],generation=installed[-1][1],base=rows[end-1]['tick']))
        previous=after
    check(reports[0]['client']!=reports[1]['client'] and
          sum(r['event']=='received' for r in rows)==sum(r['event']=='installed' for r in events) and
          all(any(o['start']<r['seq']<o['restored'] for o in opens) for r in events if r['event']=='installed')
          and d2.key(rows[-1])==(0,0),'Client réutilisé ou publication étrangère')
    return reports


def installation(c,work,info,plan):
    spec=scenario()
    a.check_boot(c,work)
    setup=c.read(work/'installation.json')
    before=info['before']
    journal=c.read(work/'intent.json')
    check(plan['before']==setup['inventory']==d2.expected(c,info,False) and not setup['enabled']
          and setup['d1']==info['dossier'] and plan['sd']==str(info['sd']) and plan['mode']=='live'
          and plan['registered']==[] and plan['script'] is None and plan['project'] is None
          and c.read(work/'scenario.json')==spec and all(plan['config'][k]==v for k,v in spec['filter'].items())
          and plan['previous']==c.digest(work/'diag-precedent.txt') and c.digest(work/'live.nro')==info['candidate'],
          'Configuration C21 différente')
    check(plan['config']['build']==journal['build']==a.REV and journal['sd']==plan['sd']
          and c.read(work/'restored.json')==dict(before=before,after=before,intent=c.digest(work/'intent.json'))
          and journal['expected']==c.digest(work/'installation.json') and journal['before']==before
          and all(a.contents(c,work/'sauvegarde'/rel.name)==journal['files'][rel.name] for rel in a.targets(c)),
          'Restauration C21 à contrôler')


def first_opening(c,work,info,sha):
    """Relire la tentative limitée au premier éditeur. Elle ne démontre pas la relance."""
    from capture import decode
    plan=c.load_plan(c.plain(work/'pilot'))
    installation(c,work,info,plan)
    check(not (work/'pilot/finish.json').exists() and not (work.parent/'bilan.json').exists()
          and not (work/'pilot/client.json').exists() and not (work/'editeur-2.log').exists()
          and not (work/'ouverture-2.json').exists(),'Une seconde ouverture est déjà enregistrée')
    entry=c.read(c.plain(work/'ouverture-1.json'))
    follow=c.plain(work.parent/'suivi.txt').read_text('utf-8-sig')
    check(entry['exit']==0 and entry['sha']==sha and entry['port']==a.port_of(info['sd'])==7878
          and entry['game']!=entry['pid'] and 'Éditeur fermé normalement. Retour à la base observé.' in follow
          and '2/2 • Démarrage du Live' in follow and 'Sortie BSD 0x00000000' in follow
          and 'Mesure interrompue | Échec réseau dans le diagnostic' in follow,
          'Arrêt du premier éditeur non confirmé')
    path=c.plain(work/'diag-interrompu.txt')
    raw=path.read_text('utf-8-sig')
    d2.boot(raw,[])
    check(re.findall(r'^build=(.+)$',raw,re.M)==['nro3-'+a.REV] and c.digest(path)!=plan['previous'],
          'Diagnostic étranger à la tentative')
    rows=[decode(s[4:]) for s in raw.splitlines() if s.startswith('V75 ')]
    start,cue,end,after=(entry[k] for k in ('start','cue','restored','after'))
    check(0<start<cue<end<after<=len(rows) and rows[0]['event']=='start' and
          rows[0]['data']['config']==plan['config'] and rows[0]['data']['game']=='13.0.5' and
          rows[0]['data']['live'] is True and rows[0]['data']['disabled']=='acmd' and
          all(r['run']==plan['config']['run'] and r['seq']==i for i,r in enumerate(rows,1)),
          'Chronologie ou identité de la tentative différente')
    installs=[r for r in rows if r['event']=='installed']
    keys=[d2.key(r) for r in installs]
    check(keys and all(start<r['seq']<=cue and not r['data']['partial'] for r in installs) and
          all([d2.key(r['data']) for r in rows if r['event']==event]==keys for event in ('received','prepared'))
          and len({key[0] for key in keys})==1 and d2.key(rows[cue-1])==keys[-1]
          and not any(r['event'] in ('refused','superseded') for r in rows)
          and [r['seq'] for r in rows if r['event']=='restored']==[end]
          and all(d2.key(r)==(0,0) for r in rows[end-1:]) and rows[after-1]['tick']>=rows[end-1]['tick']+45,
          'Installation ou retour à la base non établi')
    # Seul le recv du client fermé est attendu ici. Vérifier séparément le serveur.
    disconnects=re.findall(r'^SRV recv fd=(\d+) rc=-1 errno=104 — client disconnected$',raw,re.M)
    accepted=re.findall(r'^SRV accepted fd=(\d+) listener=(\d+)$',raw,re.M)
    check(len(accepted)==1 and disconnects==[accepted[0][0]] and raw.count('SRV recv ')==1,
          'Fermeture de la première connexion ambiguë')
    lines=raw.splitlines()
    closed=next(i for i,s in enumerate(lines) if s.startswith('SRV recv '))
    check(next(i for i,s in enumerate(lines) if s.startswith('SRV accepted '))<closed,
          'Déconnexion avant ouverture')
    startup('\n'.join(lines[:closed]+lines[closed+1:]),entry['port'])
    fds=re.findall(r'^TCP frame=\d+ .*?listen_fd=(-?\d+) ', '\n'.join(lines[closed+1:]),re.M)
    a.record('C21 • Une ouverture, éditeur fermé normalement, base rétablie. Seconde ouverture absente.')
    a.record('Après la déconnexion • descripteurs Live relevés '+str(fds)+'. Restauration vérifiée.')
    check(all(fd==accepted[0][1] for fd in fds),'Écoute Live interrompue ou remplacée après fermeture')
    return dict(run=plan['config']['run'],diag=c.digest(path),restored=c.digest(work/'restored.json'),
                opening=c.digest(work/'ouverture-1.json'),client=keys[-1][0],listen_fds=fds)


def interrupted(c,work,info,sha):
    """Relire la tentative avant le premier éditeur, sans en faire une preuve de C21."""
    plan=c.load_plan(c.plain(work/'pilot'))
    installation(c,work,info,plan)
    port=a.port_of(info['sd'])
    check(port==7878 and not (work/'pilot/finish.json').exists()
          and not any(work.glob('editeur-*.log')) and not any(work.glob('ouverture-*.json'))
          and not (work.parent/'bilan.json').exists(),'Séance déjà engagée ou résultat à examiner')
    record=c.plain(work.parent/'suivi.txt').read_text('utf-8-sig')
    check('Mesure interrompue | Le port local 7878 ne correspond pas à la copie' in record and
          'Sortie BSD 0x00000000' in record and 'Éditeur vérifié • '+a.REV[:12]+' • '+sha in record,
          'La tentative ne correspond pas à l’arrêt avant ouverture')
    diag=c.plain(work/'diag-interrompu.txt')
    raw=diag.read_text('utf-8-sig')
    d2.boot(raw,[])
    check(re.findall(r'^build=(.+)$',raw,re.M)==['nro3-'+a.REV] and
          c.digest(diag)!=plan['previous'],'Version du diagnostic interrompu différente')
    ready=startup(raw,port)
    first=None
    last=0
    from capture import decode
    for i,line in enumerate(raw.splitlines()):
        if not line.startswith('V75 '):
            continue
        row=decode(line[4:])
        check(row['run']==plan['config']['run'] and row['seq']==last+1 and d2.key(row)==(0,0)
              and row['event'] in ('start','fighter','checkpoint','dispatch','end'),
              'Capture mélangée ou activité Live avant la première ouverture')
        last=row['seq']
        if last==1:
            check(row['event']=='start' and row['data']['config']==plan['config']
                  and row['data']['game']=='13.0.5' and row['data']['live'] is True
                  and row['data']['disabled']=='acmd','Démarrage C21 différent')
        if first is None and row['event']=='fighter':
            first=i
    check(first is not None and 'SRV accepted ' not in raw and 'NRO2 Live applied ' not in raw,
          'Autre connexion ou entraînement absent')
    check(ready is not None or 'SRV game frames running' in raw or 'SRV thread entered' in raw,
          'Aucune trace du démarrage du serveur')
    progress=('écoute non encore consignée à la fermeture' if ready is None else
              'écoute consignée '+('après' if ready>first else 'avant')+' le premier relevé')
    a.record('C21 interrompu • '+progress+'. Aucun éditeur ouvert. Restauration vérifiée.')
    return dict(run=plan['config']['run'],diag=c.digest(diag),restored=c.digest(work/'restored.json'))


def review(c,work,info,sha):
    out=work/'pilot'
    plan,rows=c.verify(out,a.REV)
    d2.boot((out/'diag.txt').read_text('utf-8-sig'),[])
    installation(c,work,info,plan)
    log=c.read(out/'client.json')
    check(log==dict(run=plan['config']['run'],opens=[c.read(work/f'ouverture-{i}.json') for i in (1,2)]),
          'Suivi étranger à la séance')
    reports=analyse(rows,log['opens'],sha)
    a.record(f"C21 • {log['run']} • {rows[-1]['data']['samples']} observations, zéro perte.")
    for i,report in enumerate(reports,1):
        a.record(f"{i}/2 • client {report['client']} • génération {report['generation']} • retour à la base au passage {report['base']}.")
    return log['run'],reports


def status():
    from tkinter import messagebox
    reply=queue.Queue()
    def ask(win):
        try:
            reply.put(messagebox.askyesnocancel('C21 • Status',
                'As-tu vu « Last confirmed Live update » dans Status à chacune des deux ouvertures de Visionary ?'
                '\n\nOui pour les deux. Non si une confirmation manquait. Annuler en cas de doute.',
                parent=win,default='cancel'))
        except Exception as exc:
            reply.put(exc)
    a.messages.put(ask)
    result=reply.get()
    if isinstance(result,Exception):
        raise result
    return result


def run(c,p,root,digest,retry=None,second=False):
    c.closed()
    attempts=sorted(c.plain(x).parent for x in a.STORE.glob('A75_C21_*/session/intent.json'))
    check((not second or retry) and len(attempts)==(2 if second else 1 if retry else 0),
          'Séance C21 déjà engagée ou archive absente. Aucun rejeu.')
    info=reference(c,digest)
    sd=info['sd']
    check(root.parent==a.STORE and not {info['copy'],info['base'],a.REPO}.intersection([root,*root.parents])
          and root.stat().st_dev==sd.stat().st_dev and shutil.disk_usage(root).free>=2*2**30,
          'Emplacement des sauvegardes ou espace libre à vérifier')
    check(not os.path.lexists(c.plain(sd/c.MODS/'visionary_dev')) and
          not os.environ.get('VISIONARY_EDEN_MOD_DIR'),'Autre déploiement actif')
    prior=None
    if retry:
        image=c.plain(a.REPO/'target/release/visionary.exe')
        sha=c.digest(image)
        check(sha==retry,'Éditeur différent de la première tentative')
        prior=interrupted(c,attempts[0],info,sha)
        if second:
            other=first_opening(c,attempts[1],info,sha)
            check(other['run']!=prior['run'] and other['diag']!=prior['diag']
                  and c.digest(attempts[1]/'diag-precedent.txt')==prior['diag'],
                  'Enchaînement des deux tentatives à vérifier')
            prior=[prior,other]
        a.record('Éditeur déjà compilé et vérifié • '+sha)
    else:
        image,sha=build(c,root)
    table=sockets()
    for port in (a.port_of(sd),6969):
        check(not owners(table,port),f'Port {port} déjà occupé avant le lancement. Aucun déploiement.')
    c.closed()
    check(a.isolated(c,sd)==(info['source'],info['base'],info['copy'])
          and c.digest(info['live'])==info['candidate'],'Copie ou NRO modifié')
    exe,_=a.check_pair(c,a.STORE/'A75_Premier',info['source'],info['base'],info['copy'],sd,info['before'])
    work=c.plain(root/'session')
    work.mkdir()
    (work/'cache').mkdir()
    c.write_new(work/'scenario.json',scenario())
    diag=c.plain(sd/c.DIAG)
    shutil.copyfile(diag,work/'diag-precedent.txt')
    check(c.digest(diag)==c.digest(work/'diag-precedent.txt'),'Diagnostic mal sauvegardé')
    a.show('C21 • La copie va démarrer','Laisse Visionary fermé. Le panneau se charge des deux ouvertures.')
    try:
        wanted=d2.install(c,work,info,False)
        plan=c.prepare(sd,work/'pilot',a.REV,'live',work/'scenario.json')
        check(plan['before']==wanted and plan['registered']==[] and plan['previous']==c.digest(work/'diag-precedent.txt'),
              'Installation ou diagnostic différent')
        code=a.capture_live(c,p,work,sd,exe,plan,guide(image,sha),SETUP,reader=Trace)
    finally:
        if (work/'intent.json').exists():
            d2.restore(c,work,info,False)
        check(c.inventory(info['source'])==c.inventory(sd)==info['before'],'Inventaire final différent')
        a.record('Inventaire de la source inchangé. Copie restaurée et vérifiée.')
    a.show('Copie restaurée','Réponds uniquement pour les confirmations que tu as vues dans Status.')
    seen=status()
    c.write_new(work/'observation.json',dict(run=plan['config']['run'],confirmed=seen,exit=code&0xffffffff,editor=sha))
    check(code&0xffffffff in (0,0xc0000374),'Sortie BSD inattendue après capture')
    check(c.digest(image)==sha,'Binaire de l’éditeur modifié')
    token,reports=review(c,work,info,sha)
    result=dict(run=token,build=a.REV,reader=c.digest(Path(__file__)),d2f=digest,editor=sha,live=info['candidate'],prior=prior,
                files=d2.seal(c,work),reports=reports,confirmed=seen,exit=code&0xffffffff)
    c.write_new(root/'bilan.json',result)
    a.record('Confirmations dans Status • '+{True:'deux',False:'au moins une absente',None:'incertain'}[seen])
    a.record('Empreinte du bilan • '+c.digest(root/'bilan.json'))
    warning=' Sortie BSD anormale après capture.' if code else ''
    a.show('C21 • '+('Relance vérifiée' if seen else 'Affichage à vérifier'),
           'Copie restaurée.'+warning+' Envoie le bilan sans relancer.')


def worker(digest,retry=None,second=False):
    try:
        import msvcrt
        c,_,p=a.load_code()
        with c.plain(a.STORE/'A75_Reprise.lock').open('a+b') as lock:
            lock.seek(0)
            msvcrt.locking(lock.fileno(),msvcrt.LK_NBLCK,1)
            root=c.plain(a.STORE/('A75_C21_'+datetime.now().strftime('%Y%m%d_%H%M%S_%f')))
            root.mkdir()
            a.logfile=root/'suivi.txt'
            a.record('Résultats locaux • '+str(root))
            a.show('C21 • Vérifications','Laisse Ryujinx et Visionary fermés pendant la relecture.')
            run(c,p,root,digest,retry,second)
    except Exception as exc:
        a.record(traceback.format_exc())
        a.show('C21 • À vérifier',str(exc)+' • Envoie le bilan sans relancer.','#ffb396')
    finally:
        a.messages.put(None)


def main(digest,retry=None,second=False):
    stage='C21'
    os.environ["GIT_OPTIONAL_LOCKS"]="0"
    import tkinter as tk
    from tkinter import ttk
    check(os.name=='nt' and sys.version_info>=(3,10),'Windows et Python 3.10+ requis')
    win=tk.Tk()
    win.title('Visionary 75   •   '+stage)
    win.geometry('500x216+20+320')
    win.minsize(310,164)
    win.attributes('-topmost',True)
    win.protocol('WM_DELETE_WINDOW',win.bell)
    bar=ttk.Frame(win)
    scroll=ttk.Scrollbar(win)
    area=tk.Text(win,wrap='word',font=('Segoe UI',12),bg='#211c30',fg='white',padx=14,pady=8,
                 state='disabled',width=1,height=1,yscrollcommand=scroll.set)
    area.tag_configure('title',font=('Segoe UI',15,'bold'),spacing3=5)
    scroll.configure(command=area.yview)
    scroll.pack(side='right',fill='y')
    area.pack(fill='both',expand=True)
    def render(title,detail,color):
        area.configure(state='normal')
        area.delete('1.0','end')
        area.tag_configure('title',foreground=color)
        area.insert('end',title+'\n','title')
        area.insert('end',detail)
        area.configure(state='disabled')
        area.yview_moveto(0)
    def copy():
        try:
            tool=Path(os.environ['SystemRoot'])/'System32/WindowsPowerShell/v1.0/powershell.exe'
            command=("$ErrorActionPreference='Stop'; [Console]::InputEncoding=[Text.Encoding]::UTF8; "
                     "$value=[Console]::In.ReadToEnd(); Set-Clipboard -Value $value; "
                     "if ((Get-Clipboard -Raw) -cne $value) { exit 1 }")
            text='\n'.join(a.history).replace('\r\n','\n').replace('\n','\r\n')
            subprocess.run([str(tool),'-NoProfile','-NonInteractive','-Command',command],
                           input=text.encode('utf-8'),creationflags=subprocess.CREATE_NO_WINDOW,
                           check=True,timeout=8)
            button.configure(text='Bilan copié')
        except (OSError,KeyError,subprocess.SubprocessError):
            button.configure(text='Copie à vérifier')
            render('Bilan disponible dans suivi.txt',str(a.logfile)+'\n\n'+'\n'.join(a.history),'#ffc891')
    button=ttk.Button(bar,text='Copier le bilan',command=copy)
    button.pack(side='left',padx=8,pady=6)
    ttk.Button(bar,text='Voir le bilan',command=lambda:render(stage,'\n'.join(a.history),'#a6cbff')).pack(side='left')
    def refresh():
        try:
            while True:
                message=a.messages.get_nowait()
                if message is None:
                    bar.pack(side='bottom',fill='x',before=area)
                    win.protocol('WM_DELETE_WINDOW',win.destroy)
                    return
                if callable(message):
                    message(win)
                else:
                    render(*message)
        except queue.Empty:
            win.after(60,refresh)
    render('C21 • Relance de Visionary','Vérification de la copie en cours.','#a6cbff')
    threading.Thread(target=worker,args=(digest,retry,second),daemon=False).start()
    refresh()
    win.mainloop()
