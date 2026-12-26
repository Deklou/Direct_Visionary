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


def adr(pc, word, page):
    s = ((word >> 5 & 0x7ffff) << 2) | ((word >> 29) & 3)
    s = (s ^ 0x100000) - 0x100000
    return ((pc >> 12) + s) << 12 if page else pc + s


def pair(pc, u, w):
    # ADRP xn suivi du ADD immédiat non décalé qui lit xn.
    if (u & 0x9f000000 == 0x90000000 and w & 0xffc00000 == 0x91000000
            and u & 31 == w >> 5 & 31 != 31 and w & 31 != 31):
        return adr(pc, u, True) + (w >> 10 & 4095)


def references(a, b, lo, kind):
    changed, refs = {}, []
    for pc in range(128, lo, 4):
        x, y = unpack_from('<I', a, pc)[0], unpack_from('<I', b, pc)[0]
        if x != y:
            changed[pc] = kind(x, y)
        if x & 0x9f000000 == 0x10000000 and x & 31 != 31:
            if x == y or changed[pc] == 'ADR':
                refs.append((pc, 'ADR', adr(pc, x, False), adr(pc, y, False)))
        if pc + 8 > lo or x & 0x9f000000 != 0x90000000:
            continue
        u, v = unpack_from('<I', a, pc+4)[0], unpack_from('<I', b, pc+4)[0]
        left, right = pair(pc, x, u), pair(pc, y, v)
        if (left is not None and right is not None and (x == y or kind(x,y) == 'ADRP')
                and (u == v or kind(u,v) == 'ADD')):
            refs.append((pc, 'paire', left, right))
    return changed, refs


def locations(a, b, bounds, rotation, code):
    lo, hi = bounds
    start, size, shift = rotation
    mid, stop = start+size, start+size+shift

    def moved_to(x):
        if start <= x < mid:
            return x+shift
        if mid <= x < stop:
            return x-size
        return x

    constants = {i for i in range(lo, hi) if a[i] != b[i] and not start <= i < stop}
    before = len(constants)
    table = rela(a, bounds)
    relocs, failed = [], []
    valid = table and table == rela(b, bounds) and stop <= table[0]
    if valid:
        for pos in range(*table, 24):
            target, tag, x = unpack_from('<QQq', a, pos)
            other, second, y = unpack_from('<QQq', b, pos)
            if tag != 1027 or x == y and x == moved_to(x):
                continue
            if (tag == second and target == other and hi <= target <= len(a)-8
                    and moved_to(x) == y):
                relocs.append((pos, target, x, y))
                constants.difference_update(range(pos+16, pos+24))
            else:
                failed.append(pos)
    print('Constantes hors déplacement •', before, 'octets • renvois relatifs vérifiés', len(relocs),
          '• reste', len(constants), '• RELA incohérentes', len(failed))
    if not valid:
        print('Table RELA absente ou différente.')
    changed, refs = code
    pages = {pc for pc in changed if changed[pc]=='ADRP'}
    covered, checked, wrong = set(), [], []
    for pc, label, x, y in refs:
        if x == y and x == moved_to(x):
            continue
        if moved_to(x) != y:
            wrong.append(pc)
            continue
        checked.append((pc, label, x, y))
        covered.add(pc)
        if label == 'paire':
            covered.add(pc+4)
    missing = changed.keys() - covered
    print('Adresses complètes •', dict(Counter(r[1] for r in checked)),
          '• ADRP modifiés appariés', f'{len(pages & covered)}/{len(pages)}',
          '• instructions modifiées sans preuve', len(missing), '• destinations incohérentes', len(wrong))
    if missing or wrong:
        print('Premières positions à vérifier', sorted(missing | set(wrong))[:8])
    if valid and not (constants or failed or wrong or missing):
        return tuple(relocs), tuple(checked)


def moved(a, b, first, second, bounds, kind):
    lo, hi = bounds
    require(len(first)==len(second) and first!=second and a.count(first)==b.count(second)==1,
            'Chemins non comparables')
    require(len(a)==len(b) and a[:64]==b[:64] and a[96:128]==b[96:128] and a[hi:]==b[hi:],
            'Écart supplémentaire hors des sections étudiées')
    i, j = a.index(first), b.index(second)
    if i > j:
        a, b, first, second, i, j = b, a, second, first, j, i
    end = len(first)
    require(lo<=i<j and j+end<=hi, 'Positions de compilation non comparables')
    # Délimiter les découpages possibles sans choisir de frontière arbitraire.
    while j+end < hi and a[i+end] == b[j+end]:
        end += 1
    front = 0
    while i-front>lo and a[i-front-1]==b[j-front-1]:
        front += 1
    require((front+1)*(end-len(first)+1)<=65536, 'Trop de frontières à examiner')
    choices = []
    for back in range(front+1):
        for stop in range(len(first), end+1):
            start = i-back
            if (a[i+stop:j+stop]==b[start:j-back] and (start==lo or a[start-1]==b[start-1])
                    and (j+stop==hi or a[j+stop]==b[j+stop])):
                choices.append((start, stop+back, j-i))
    print('Découpages possibles •', len(choices))
    if not choices or len(choices)>8:
        print('Déplacement absent ou trop ambigu. Comparaison non établie.')
        return False
    code = references(a, b, lo, kind)
    models = []
    for number, item in enumerate(choices, 1):
        print('Découpage', number, '• début, longueur, décalage', item)
        result = locations(a, b, bounds, item, code)
        if result is not None:
            models.append(result)
    if models and all(m == models[0] for m in models):
        print('Découpages compatibles', f'{len(models)}/{len(choices)}',
              '• une seule série de renvois et de destinations vérifiée.')
        print('Écarts statiques couverts pour ce Live, hors identifiant de compilation.')
        return True
    print('Aucun modèle complet ou destinations divergentes. Comparaison non établie.')
    return False



def main(seal):
    c = tool('bsd_impact_local.py')
    compare = tool('bsd_impact.py')['describe_diff']
    info = tool('bsd_chemins.py')
    store = c['plain'](Path.home()/'Desktop/Visionary_Test/validation')
    a,b,d = load(store,seal,c,compare)
    print('Bilan et trois Live relus • lecture seule')
    outside_id(a,b,d)
    first,second = roots(a,b)
    require(c['layout'](a)==c['layout'](b)==c['layout'](d) and c['layout'](a)
            and c['layout'](a)[0] % 4 == 0, 'Sections différentes')
    print('Même dossier • écarts limités à la révision et à l’identifiant de compilation.')
    result = moved(a,b,first,second,c['layout'](a),info['code_class'])
    print('Portée limitée au Live. Aucun test en jeu ni reclassement de séance.')
    return result


if __name__ == '__main__':
    try:
        if not main(sys.argv[1]):
            raise SystemExit(1)
    except Exception as error:
        print('Lecture interrompue •',type(error).__name__,str(error)[:200])
        raise SystemExit(1) from None
