"""Relire la comparaison locale sans compilation, écriture ou lancement de programme."""
from collections import Counter
from struct import unpack_from
from hashlib import sha256
from pathlib import Path
import re
import sys
from urllib.request import urlopen


TOOLS = '3d15d09c1a59ea14554a7d43f9fa17b724ef4a90'
FILES = {
    'bsd_impact_local.py':'d70d027f98293be3d4a9d11b6ade5bdd24d8d8dd1a351b42675dd0cbcc150f75',
    'bsd_impact.py':'19177ce8442e17bad9f41e3d9f525ed5c324c34190d07044bf9ef67c4aa7faf7',
    'bsd_chemins.py':'ef74d0e3c182deb13dc6364a822dfe6bb72144cbdc6228c9c0426426ba18c07a',
}


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def tool(name):
    with urlopen(f'https://raw.githubusercontent.com/Deklou/Direct_Visionary/{TOOLS}/scripts/{name}',timeout=30) as reply:
        raw = reply.read()
    require(sha256(raw).hexdigest()==FILES[name], 'Empreinte différente pour '+name)
    scope = {'__name__':'lecture'}
    exec(compile(raw,name,'exec'),scope)
    return scope


def load(store, seal, c, compare):
    path = c['locate'](store,'A75_Comparaison_*/bilan.json',seal)
    report = c['json_file'](path)
    before, after = c['BEFORE'], c['AFTER']
    require((report['avant'],report['apres'])==(before,after),'Révisions différentes')
    a, _, _ = c['campaign'](store,report['bilan_charge'])
    b, d = (c['plain'](path.parent/name).read_bytes() for name in ('temoin.nro','candidat.nro'))
    for image,rev,key in ((a,before,'archive'),(b,before,'temoin'),(d,after,'candidat')):
        require(c['info'](image,rev)==report[key], 'Données modifiées pour '+key)
    require(c['delta'](a,b)==report['reproduction'] and (a==b)==report['archive_identique'],
            'Recompilation différente du bilan')
    for key,source in (('direct',a),('paire',b)):
        recalc = c['evaluate'](compare,source,d)
        require(recalc==report[key], 'Résultat différent pour '+key)
    require(report['paire']['strict'] and not report['direct']['strict'], 'Cas de comparaison différent')
    require(c['digest'](path.read_bytes())==seal,'Bilan modifié')
    return a,b,d


def roots(a,b):
    # Le dossier temporaire a déjà été supprimé. Seule sa chaîne dans le NRO est lue.
    win = Path.home().as_posix()
    require(re.fullmatch(r'[A-Za-z]:/[^\r\n]+',win),'Profil Windows non reconnu')
    home = ('/mnt/'+win[0].lower()+win[2:]+'/').encode()
    origin = home+b'Desktop/Direct_Visionary_Test/'
    pattern = re.escape(home)+rb'AppData/Local/Temp/[a-zA-Z0-9_-]{8}/s/'
    found = re.findall(pattern,b)
    require(len(found)==1 and a.count(origin)==1 and origin not in b and found[0] not in a,
            'Chemins de compilation ambigus')
    return origin,found[0]


def outside_id(a,b,d):
    require(len(a)==len(b)==len(d),'Tailles différentes')
    first = {i for i,(x,y) in enumerate(zip(a,b)) if x!=y and not 64<=i<96}
    second = {i for i,(x,y) in enumerate(zip(b,d)) if x!=y and not 64<=i<96}
    require(first and second and not first.intersection(second),'Modifications superposées ou absentes')
    print('Hors identifiant • à révision fixe',len(first),'• à dossier fixe',len(second),'• recoupement 0')


def rela(a, bounds):
    # Table ELF64 du module. Sans les trois balises, aucune adresse n'est retenue.
    lo,hi = bounds
    mod, = unpack_from('<I',a,4)
    if a[mod:mod+4]!=b'MOD0' or mod+8>len(a):
        return None
    dyn = mod + unpack_from('<i',a,mod+4)[0]
    if dyn<0 or dyn+16>len(a):
        return None
    tags = {}
    for p in range(dyn,min(len(a)-15,dyn+4096),16):
        tag,val = unpack_from('<QQ',a,p)
        if not tag:
            break
        if tag in (7,8,9):
            if tag in tags:
                return None
            tags[tag]=val
    else:
        return None
    if set(tags)!={7,8,9} or tags[9]!=24 or tags[8]%24 or not lo<=tags[7]<tags[7]+tags[8]<=hi:
        return None
    return tags[7],tags[7]+tags[8]


def locations(a,b,bounds,rotation,kind):
    # a contient le chemin le plus à gauche. b le contient après le bloc voisin.
    lo,hi = bounds
    start,size,shift = rotation
    mid,stop = start+size,start+size+shift
    def moved_to(x):
        if start<=x<mid:
            return x+shift
        if mid<=x<stop:
            return x-size
        return None

    constants = {i for i in range(lo,hi) if a[i]!=b[i] and not start<=i<stop}
    before = len(constants)
    table = rela(a,bounds)
    resolved = 0
    if table and table==rela(b,bounds) and stop<=table[0]:
        for pos in range(*table,24):
            target,tag,x = unpack_from('<QQq',a,pos)
            other,second,y = unpack_from('<QQq',b,pos)
            if (tag==second==1027 and target==other and hi<=target<=len(a)-8 and x!=y
                    and moved_to(x)==y):
                resolved+=1
                constants.difference_update(range(pos+16,pos+24))
    print('Constantes hors déplacement •',before,'octets • table RELA',table,
          '• renvois relatifs vérifiés',resolved,'• reste',len(constants))
    if constants:
        print('Premières positions restantes',sorted(constants)[:10])
    pages,low = set(),set()
    for x in range(start,stop):
        y=moved_to(x)
        pages.add((x>>12,y>>12))
        low.add((x&4095,y&4095))

    def addr(pc,w,page):
        s=((w>>5 & 0x7ffff)<<2) | ((w>>29)&3)
        s=(s^0x100000)-0x100000
        return (pc>>12)+s if page else pc+s

    counts = Counter()
    unknown = []
    for pc in range(128,lo,4):
        if a[pc:pc+4]==b[pc:pc+4]:
            continue
        x,y=(unpack_from('<I',im,pc)[0] for im in (a,b))
        mode=kind(x,y)
        if mode=='ADR' and moved_to(addr(pc,x,False))==addr(pc,y,False):
            counts['référence directe']+=1
        elif mode=='ADRP' and (addr(pc,x,True),addr(pc,y,True)) in pages:
            counts['page compatible']+=1
        elif mode=='ADD' and ((x>>10&4095),(y>>10&4095)) in low:
            # Deux instructions adjacentes, avec le même registre de base.
            u,v=(unpack_from('<I',im,pc-4)[0] for im in (a,b))
            if (u&0x9f000000==v&0x9f000000==0x90000000 and u&31==v&31==x>>5&31!=31
                    and moved_to((addr(pc-4,u,True)<<12)+(x>>10&4095))
                    ==(addr(pc-4,v,True)<<12)+(y>>10&4095)):
                counts['paire adjacente']+=1
            else:
                counts['partie basse compatible']+=1
        else:
            unknown.append((pc,mode))
    print('Instructions •',dict(counts),'• hors modèle',len(unknown),unknown[:5])
    print('Une page ou une partie basse compatible ne prouve pas à elle seule la destination finale.')


def moved(a,b,first,second,bounds,kind):
    # Tester uniquement un déplacement contigu contenant le chemin connu.
    lo,hi = bounds
    i,j = a.index(first),b.index(second)
    if i>j:
        a,b,first,second,i,j = b,a,second,first,j,i
    end = len(first)
    if i==j or i<lo or j+end>hi:
        return
    while j+end < hi and end < 512 and a[i+end] == b[j+end]:
        end += 1
    front = 0
    while i-front>lo and front<64 and a[i-front-1]==b[j-front-1]:
        front += 1
    # Une rotation exacte exige le même contenu sur toute la plage intermédiaire.
    choices = []
    for back in range(front+1):
        for stop in range(len(first),end+1):
            start = i-back
            size = stop+back
            if a[i+stop:j+stop] == b[start:j-back] and (start==lo or a[start-1]==b[start-1]) and (j+stop==hi or a[j+stop]==b[j+stop]):
                choices.append((start,size,j-i))
    if choices:
        start,size,width = choices[0]
        outside = sum(a[x]!=b[x] for x in range(lo,hi) if not start<=x<start+size+width)
        print('Déplacement contigu couvrant les deux chemins • solutions',len(choices),
              '• taille et décalage possibles',size,width,'• écarts restants dans les constantes',outside)
        if len(choices) > 1:
            print('Découpage ambigu. Chiffres indicatifs pour la première possibilité uniquement.')
        locations(a,b,bounds,choices[0],kind)
    else:
        print('Aucun déplacement contigu isolé identifié pour le chemin.')


def main(seal):
    c = tool('bsd_impact_local.py')
    compare = tool('bsd_impact.py')['describe_diff']
    info = tool('bsd_chemins.py')
    store = c['plain'](Path.home()/'Desktop/Visionary_Test/validation')
    a,b,d = load(store,seal,c,compare)
    print('Bilan et trois Live relus • lecture seule')
    outside_id(a,b,d)
    first,second = roots(a,b)
    info['analyse'](a,b,first,second)
    moved(a,b,first,second,c['layout'](a),info['code_class'])
    print('Aucune séance reclassée.')


if __name__ == '__main__':
    try:
        main(sys.argv[1])
    except Exception as error:
        print('Lecture interrompue •',type(error).__name__,str(error)[:200])
        raise SystemExit(1) from None
