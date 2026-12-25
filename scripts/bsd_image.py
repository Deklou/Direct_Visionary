"""Témoin visuel B4. Processus séparé, uniquement la fenêtre de jeu de la copie."""
from collections import deque
from contextlib import ExitStack
from ctypes import (POINTER, Structure, byref, c_int, c_longlong, c_uint, c_void_p,
                    c_wchar_p, cast, create_string_buffer, create_unicode_buffer, sizeof, string_at)
import ctypes
import hashlib
import json
from pathlib import Path
import struct
import sys
import time
from uuid import UUID
import zlib

P, U, I = c_void_p, c_uint, c_int
BGRA = 87
ITEM = '79c3f95b-31f7-4ec2-a464-632ef5d30760'
INTEROP = '3628e81b-3cac-4c60-b7f4-23ce0e0c3356'
POOL = '589b103f-6bbc-5df5-a991-02e28b3b66d5'
DEVICE = 'a37624ab-8d5f-4650-9d3e-9eae3d9bc670'
DXGI = '54ec77fa-1377-44e6-8c32-88fd5f44c84c'
ACCESS = 'a9b3d012-3df2-4ee3-b8d1-8695f457d3c1'
TEXTURE = '6f15aaf2-d208-4e89-9ab4-489535d34f9c'
CLOSABLE = '30d5a829-7fa4-4026-83bb-d75bae4ea99e'


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def guid(key):
    return create_string_buffer(UUID(key).bytes_le, 16)


def native(lib, name, result, *args):
    method = getattr(lib, name)
    method.argtypes, method.restype = args, result
    return method


def checked(code):
    if code < 0:
        raise OSError(f'Capture Windows 0x{code & 0xffffffff:08X}')


def call(obj, slot, types=(), *args, result=I):
    require(obj, 'Interface Windows absente')
    entry = cast(obj, POINTER(POINTER(P)))[0][slot]
    value = ctypes.WINFUNCTYPE(result, P, *types)(entry)(obj, *args)
    if result is I:
        checked(value)


def own(stack, ptr, close=False):
    require(ptr, 'Objet Windows absent')
    stack.callback(call, ptr, 2, result=U)
    if close:
        closer = query(stack, ptr, CLOSABLE)
        stack.callback(call, closer, 6)
    return ptr


def query(stack, obj, key, slot=0):
    out = P()
    call(obj, slot, (P,P), guid(key), byref(out))
    return own(stack, out)


def factory(stack, lib, name, key):
    cls = 'Windows.Graphics.Capture.'+name
    handle, out = P(), P()
    checked(native(lib,'WindowsCreateString',I,c_wchar_p,U,P)(cls,len(cls),byref(handle)))
    try:
        checked(native(lib,'RoGetActivationFactory',I,P,P,P)(handle,guid(key),byref(out)))
    finally:
        native(lib,'WindowsDeleteString',I,P)(handle)
    return own(stack,out)


def window(user,pid):
    candidates = []
    owner = native(user,'GetWindowThreadProcessId',U,P,P)
    visible = native(user,'IsWindowVisible',I,P)
    title = native(user,'GetWindowTextW',I,P,c_wchar_p,I)
    rect = native(user,'GetClientRect',I,P,P)
    @ctypes.WINFUNCTYPE(I,P,P)
    def visit(hwnd,_):
        p,box,name = U(),(I*4)(),create_unicode_buffer(512)
        if (owner(hwnd,byref(p)) and p.value==pid and visible(hwnd)
                and title(hwnd,name,len(name)) and 'ryujinx' in name.value.lower()
                and rect(hwnd,box) and box[2]>=500 and box[3]>=300):
            candidates.append(hwnd)
        return 1
    require(native(user,'EnumWindows',I,P,P)(visit,None) and len(candidates)==1,
            'Fenêtre Ryujinx absente ou ambiguë')
    return candidates[0]


class Mapping(Structure):
    _fields_ = [('data',P),('pitch',U),('depth',U)]


def bitmap(width,height):
    return create_string_buffer(struct.pack('<IiiHHIIiiII',40,width,-height,1,32,0,0,0,0,0,0))


class Scale:
    """Réduire le centre de la fenêtre dans un bitmap mémoire, sans lecture du bureau."""
    def __init__(self,stack,w,h):
        g = ctypes.WinDLL('gdi32')
        self.top = max(60,h//10)
        self.bottom = max(34,h//16)
        self.w = min(w,960)
        self.h = min(660,round((h-self.top-self.bottom)*self.w/w))
        self.w = round(self.h*w/(h-self.top-self.bottom))
        self.dc = native(g,'CreateCompatibleDC',P,P)(None)
        require(self.dc,'Contexte image absent')
        stack.callback(native(g,'DeleteDC',I,P),self.dc)
        self.bits = P()
        dib = native(g,'CreateDIBSection',P,P,P,U,P,P,U)(
            self.dc,bitmap(self.w,self.h),0,byref(self.bits),None,0)
        require(dib and self.bits,'Bitmap absent')
        stack.callback(native(g,'DeleteObject',I,P),dib)
        select = native(g,'SelectObject',P,P,P)
        old = select(self.dc,dib)
        require(old,'Sélection du bitmap impossible')
        stack.callback(select,self.dc,old)
        native(g,'SetStretchBltMode',I,P,I)(self.dc,3)
        self.stretch = native(g,'StretchDIBits',I,P,*([I]*8),P,P,U,U)
        self.flush = native(g,'GdiFlush',I)

    def pixels(self,m,w,h):
        require(m.data and w*4<=m.pitch<=65536 and not m.pitch%4,'Ligne image invalide')
        height = h-self.top-self.bottom
        lines = self.stretch(self.dc,0,0,self.w,self.h,0,0,w,height,m.data+self.top*m.pitch,
                             bitmap(m.pitch//4,height),0,0x00CC0020)
        require(lines>0 and self.flush(),'Redimensionnement impossible')
        return string_at(self.bits,4*self.w*self.h)


class Camera:
    def __init__(self,stack):
        require(sizeof(P)==8,'Python Windows 64 bits requis')
        win, d3d = ctypes.WinDLL('combase'), ctypes.WinDLL('d3d11')
        checked(native(win,'RoInitialize',I,U)(1))
        stack.callback(native(win,'RoUninitialize',None))
        self.interop = factory(stack,win,'GraphicsCaptureItem',INTEROP)
        self.statics = factory(stack,win,'Direct3D11CaptureFramePool',POOL)
        self.device,self.context,self.api = P(),P(),P()
        create = native(d3d,'D3D11CreateDevice',I,P,U,P,U,P,U,U,P,P,P)
        checked(create(None,1,None,32,None,0,7,byref(self.device),None,byref(self.context)))
        own(stack,self.device)
        own(stack,self.context)
        dxgi = query(stack,self.device,DXGI)
        checked(native(d3d,'CreateDirect3D11DeviceFromDXGIDevice',I,P,P)(dxgi,byref(self.api)))
        self.api = query(stack,own(stack,self.api),DEVICE)

    def start(self,stack,pid):
        user = ctypes.WinDLL('user32')
        hwnd = window(user,pid)
        item,size,self.pool,session = P(),(I*2)(),P(),P()
        # IGraphicsCaptureItemInterop.CreateForWindow, puis IGraphicsCaptureItem.Size
        call(self.interop,3,(P,P,P),hwnd,guid(ITEM),byref(item))
        own(stack,item)
        require(hwnd==window(user,pid),'Fenêtre de jeu remplacée')
        call(item,7,(P,),byref(size))
        self.w,self.h = size
        require(500<=self.w<=8192 and 300<=self.h<=4320,'Taille de la fenêtre incompatible')
        self.scale = Scale(stack,self.w,self.h)
        # SizeInt32 est passé par valeur sur Windows x64.
        size64 = self.w | (self.h<<32)
        call(self.statics,6,(P,I,I,c_longlong,P),self.api,BGRA,3,size64,byref(self.pool))
        own(stack,self.pool,True)
        call(self.pool,10,(P,P),item,byref(session))
        own(stack,session,True)
        self.stage = P()
        desc = (U*11)(self.w,self.h,1,1,BGRA,1,0,3,0,0x20000,0)
        call(self.device,5,(P,P,P),byref(desc),None,byref(self.stage))
        own(stack,self.stage)
        call(session,6)

    def read(self):
        with ExitStack() as frame:
            shot = P()
            call(self.pool,7,(P,),byref(shot))
            if not shot:
                return None
            own(frame,shot,True)
            size,surface,pts = (I*2)(),P(),c_longlong()
            call(shot,8,(P,),byref(size))
            require(tuple(size)==(self.w,self.h),'Fenêtre redimensionnée en cours de capture')
            call(shot,7,(P,),byref(pts))
            call(shot,6,(P,),byref(surface))
            access = query(frame,own(frame,surface),ACCESS)
            texture = query(frame,access,TEXTURE,3)
            desc = (U*11)()
            call(texture,10,(P,),byref(desc),result=None)
            require(desc[:7]==[self.w,self.h,1,1,BGRA,1,0],'Surface graphique inattendue')
            call(self.context,47,(P,P),self.stage,texture,result=None)
            mapped = Mapping()
            call(self.context,14,(P,U,U,U,P),self.stage,0,1,0,byref(mapped))
            frame.callback(call,self.context,15,(P,U),self.stage,0,result=None)
            return pts.value,self.scale.pixels(mapped,self.w,self.h)


def png(w,h,bgra):
    def chunk(tag,body):
        return struct.pack('>I',len(body))+tag+body+struct.pack('>I',zlib.crc32(tag+body))
    rgb = bytearray(w*h*3)
    for k in range(3):
        rgb[k::3] = bgra[2-k::4]
    scan = b''.join(b'\0'+rgb[j:j+w*3] for j in range(0,len(rgb),w*3))
    return (b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',w,h,8,2,0,0,0))
            +chunk(b'IDAT',zlib.compress(scan,2))+chunk(b'IEND',b''))


def record(camera,folder):
    frames = deque(maxlen=120)
    start = last = fresh = time.monotonic()
    stop = None
    ready = False
    while True:
        now = time.monotonic()
        require(now-start<105,'Délai du contrôle visuel dépassé')
        if stop is None and (folder/'impact').is_file():
            stop = now
        if stop is not None and now-stop>=.95:
            break
        if (folder/'annuler').exists():
            return []
        result = camera.read()
        if result is None:
            require(now-last<3,'Images de la fenêtre interrompues')
            time.sleep(.004)
            continue
        last = now
        pts,pixels = result
        if frames and pts-frames[-1][0]<240000:
            require(now-fresh<3,'Horloge des images interrompue')
            continue
        fresh = now
        frames.append((pts,pixels))
        if not ready:
            levels = pixels[1::1596]
            if len(frames)>=5 and levels and max(levels)-min(levels)>40 and max(levels)>100:
                (folder/'pret').touch(exist_ok=False)
                ready = True
            require(now-start<6,'Fenêtre sans image de jeu exploitable')
    require(ready and len(frames)>=12,'Séquence trop courte')
    return list(frames)


def main():
    with ExitStack() as stack:
        cam = Camera(stack)
        if sys.argv[1:]==['check']:
            test = Scale(stack,640,480)
            source = create_string_buffer(bytes([17,80,224,255])*(640*480))
            mapping = Mapping(cast(source,P),640*4,0)
            pixels = test.pixels(mapping,640,480)
            require(pixels[:3]==pixels[-4:-1]==bytes([17,80,224]),'Conversion image impossible')
            return
        pid,path = sys.argv[1:]
        folder = Path(path)
        cam.start(stack,int(pid))
        frames = record(cam,folder)
    if frames:
        entries = []
        for i,(pts,pixels) in enumerate(frames):
            image = png(cam.scale.w,cam.scale.h,pixels)
            name = f'{i:03}.png'
            (folder/name).write_bytes(image)
            entries.append(dict(image=name,pts=pts,sha256=hashlib.sha256(image).hexdigest()))
        with (folder/'images.json').open('x') as out:
            json.dump(entries,out)


if __name__=='__main__':
    main()
