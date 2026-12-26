"""Reproductibilité du Live à révision constante. Le résultat ne valide aucune séance."""
from collections import Counter
import hashlib
from pathlib import Path
import re
from struct import unpack_from, pack


def offsets(blob, pattern):
    return [m.start() for m in re.finditer(re.escape(pattern),blob)]


def code_class(a,b):
    # Seuls les champs immédiats peuvent varier dans ces catégories.
    for name, mask, opcode, immediate in (
        ('ADRP',0x9f000000,0x90000000,0x60ffffe0),
        ('ADR',0x9f000000,0x10000000,0x60ffffe0),
        ('ADD',0xffc00000,0x91000000,0x003ffc00),
        ('LDR/STR',0x3b000000,0x39000000,0x003ffc00),
        ('LDR littéral',0x3b000000,0x18000000,0x00ffffe0),
    ):
        if a & mask == opcode and not (a^b) & ~immediate:
            return name
    return 'autre'


def analyse(a,b,first,second):
    if (len(a) != len(b) or a[16:64] != b[16:64] or a[16:20] != b'NRO0'
            or len(first) != len(second) or first == second):
        raise ValueError('Comparaison de structure ou chemins impossible')
    base,size,ro,n = unpack_from('<IIII',a,32)
    if base != 0 or not 128 <= size == ro < ro+n <= len(a) or ro % 4:
        raise ValueError('Bornes des sections')
    pos = [offsets(a,first), offsets(b,second)]
    print('Sections',ro,n,'• positions des racines',pos)
    print('Occurrences croisées',len(offsets(a,second)),len(offsets(b,first)))
    cut = (0,64,96,128,ro,ro+n,len(a))
    print('Écarts début, ID, en-tête, code, constantes, suite',
          [sum(x!=y for x,y in zip(a[i:j],b[i:j])) for i,j in zip(cut,cut[1:])])
    types = Counter()
    code = hashlib.sha256()
    for i in range(128,ro,4):
        if a[i:i+4] != b[i:i+4]:
            x,y = (unpack_from('<I',z,i)[0] for z in (a,b))
            types[code_class(x,y)] += 1
            code.update(pack('<III',i,x,y))
    print('Mots modifiés',dict(types),'• empreinte des changements de code',code.hexdigest())
    # Décrire les déplacements dans les constantes sans publier de chaînes.
    left,right = a[ro:ro+n], b[ro:ro+n]
    diff = [i for i,(x,y) in enumerate(zip(left,right)) if x!=y]
    spans = []
    for i in diff:
        if not spans or i-spans[-1][1] > 64:
            spans.append([i,i,1])
        else:
            spans[-1][1] = i
            spans[-1][2] += 1
    print('Plages de constantes',len(spans),'• principales (début, fin, écarts)',
          sorted(spans,key=lambda s:-s[2])[:8])
    if len(pos[0]) != 1 or len(pos[1]) != 1 or not all(
            ro <= p[0] <= ro+n-len(first) for p in pos):
        return
    # Comparer la distribution des octets hors des deux préfixes connus.
    L = Counter(left) - Counter(first)
    R = Counter(right) - Counter(second)
    print('Distribution • excédents hors racines',sum((L-R).values()),sum((R-L).values()))
    moves = Counter()
    seen = -32
    for i in diff:
        if i < seen+32 or i+32 > n:
            continue
        seen = i
        part = left[i:i+32]
        start, end = max(0,i-65536), min(n,i+65568)
        j = right.find(part,start,end)
        if j != -1 and right.find(part,j+1,end) == -1:
            moves[j-i] += 1
    print('Principaux déplacements de séquences uniques de 32 octets',moves.most_common(10))


def ci():
    import os
    import subprocess
    import shutil
    import tempfile
    from bsd_impact_local import BEFORE, digest
    src = Path.cwd()
    if os.getenv('GITHUB_ACTIONS') != 'true':
        raise ValueError('Essai limité à la CI')
    def git(repo,*args):
        return subprocess.check_output(['git',*args],cwd=repo,text=True).strip()
    if git(src,'rev-parse','HEAD') != BEFORE or git(src,'status','--porcelain'):
        raise ValueError('Révision de départ différente')
    with tempfile.TemporaryDirectory(dir='/tmp',prefix='vr-') as name:
        base = Path(name)
        first = base/'Desktop/Direct_Visionary_Test'
        second = base/'AppData/Local/Temp/controle/s'
        off = base/'off.txt'
        off.write_text('acmd\n',encoding='ascii')
        def build(folder):
            folder.parent.mkdir(exist_ok=True,parents=True)
            shutil.copytree(src,folder,symlinks=True)
            git(folder,'checkout','--quiet','--detach',BEFORE)
            if git(folder,'rev-parse','HEAD') != BEFORE or git(folder,'status','--porcelain'):
                raise ValueError('Sources différentes')
            root = folder/'plugins/slight_replica'
            target = root/'target'
            if target.exists():
                raise ValueError('Répertoire de sortie existant')
            subprocess.run(['python3','tools/build_plugin.py','--debug-off',str(off)],cwd=root,
                           env=dict(os.environ,CARGO_TARGET_DIR='target',CARGO_TERM_COLOR='never'),check=True)
            if git(folder,'diff','--name-only','HEAD'):
                raise ValueError('Source modifiée')
            image = (target/'aarch64-skyline-switch/release/lib_effect_viewer.nro').read_bytes()
            if image != (target/'output/lib_effect_viewer.nro').read_bytes() or image.count(BEFORE.encode()) != 2:
                raise ValueError('Sortie Live différente')
            print('Live',len(image),digest(image),'révision',offsets(image,BEFORE.encode()),flush=True)
            return image
        a = build(first)
        first.rename(base/'premiere')
        b = build(second)
        analyse(a,b,(str(first)+'/').encode(),(str(second)+'/').encode())
        again = build(first)
        if a != again:
            raise ValueError('Deux compilations successives au même endroit diffèrent')
        print('Reproduction au même emplacement • identique')


if __name__ == '__main__':
    ci()
