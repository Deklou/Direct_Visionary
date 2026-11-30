// Native parameter routes confirmed by the diagnostic sessions. Motion is the hash at the
// getter, not the motion observed later when the damage becomes visible.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub kind: i32,
    pub status: i32,
    pub motion: u64,
    pub parent: u64,
    pub child: u64,
    pub label: &'static str,
    pub vanilla: f32,
    pub integer: bool,
    pub min: f32,
    pub max: f32,
}
const N: u64 = 0xf899192aa;
const S: u64 = 0xfea97fe73;
const HI: u64 = 0x1086bc4a93;
const LW: u64 = 0x1018dfb2f4;
const fn p(kind:i32,status:i32,motion:u64,parent:u64,child:u64,label:&'static str,vanilla:f32,integer:bool,min:f32,max:f32)->Param {
    Param{kind,status,motion,parent,child,label,vanilla,integer,min,max}
}
pub const PARAMS: &[Param] = &[
    p(26,0x1e6,0x11e6de2cf4,N,0x1ba36e915b,"Maximum charge damage",10.,false,0.,50.),
    p(27,0x1e6,0x11e6de2cf4,N,0x1ba36e915b,"Maximum charge damage",10.,false,0.,50.),
    p(35,0x1e4,0x11e6de2cf4,N,0x1ba36e915b,"Maximum charge damage",10.,false,0.,50.),
    p(35,0x1e3,0x1181730ccc,N,0x1b1108ebc5,"Medium charge damage",0.,false,0.,50.),
    p(38,0x1e3,0xf3c6351ed,S,0xcbabd4249,"Rush damage",5.,false,0.,50.),
    p(38,0x1e5,0xf7ec5b09a,S,0x11db8f2b03,"Explosion damage budget",5.,false,0.,50.),
    p(38,0x1e5,0xf7ec5b09a,S,0x206edc2d9e,"Explosion interval",10.,true,1.,120.),
    p(6,0x1f3,0x122b52813b,S,0x13190e3939,"Charge damage threshold",100.,false,0.,999.),
    p(6,0x1f3,0x122b52813b,S,0xfb15550ff,"Charge damage interval",26.,false,1.,120.),
    p(6,0x1f4,0xe2b956c37,S,0x13190e3939,"Charge damage threshold",100.,false,0.,999.),
    p(6,0x1f4,0xe2b956c37,S,0xfb15550ff,"Charge damage interval",26.,false,1.,120.),
    p(6,0x1f5,0xe86240325,S,0x13190e3939,"Charge damage threshold",100.,false,0.,999.),
    p(6,0x1f5,0xe86240325,S,0xfb15550ff,"Charge damage interval",26.,false,1.,120.),
    p(42,0x1fb,0x13df9f0b3c,LW,0x13190e3939,"Charge damage threshold",100.,false,0.,999.),
    p(42,0x1fb,0x13df9f0b3c,LW,0xfb15550ff,"Charge damage interval",30.,false,1.,120.),
    p(42,0x1fc,0xf09c76550,LW,0x13190e3939,"Charge damage threshold",100.,false,0.,999.),
    p(42,0x1fc,0xf09c76550,LW,0xfb15550ff,"Charge damage interval",30.,false,1.,120.),
    p(42,0x1fd,0xfa4760a42,LW,0x13190e3939,"Charge damage threshold",100.,false,0.,999.),
    p(42,0x1fd,0xfa4760a42,LW,0xfb15550ff,"Charge damage interval",30.,false,1.,120.),
    p(71,0x1e4,0x11713d6de7,S,0x15bbf63010,"Failed lariat damage",4.,false,0.,50.),
    p(39,0x1f4,0x13e5efd33f,HI,0x2129bdee8d,"Ceiling explosion damage",5.,false,0.,50.),
];
impl Param {
    pub fn valid(self,value:f32)->bool {
        value.is_finite() && (self.min..=self.max).contains(&value) && (!self.integer || value.fract()==0.)
    }
}
