"""Line follower robot, v5: a wedge of a car with its wheels at the back, the motors pointing forward under the Kode Dot, one U for its cable and long arms from beside the screen.
Built from zero in SolidCraft. Millimetres; x forward, y left, z up; the drive axle is over the origin."""
import solidcraft as sc, sys, json, math
OUT='/tmp/cad/slim5'
XZ={"origin":[0,0,0],"x_dir":[1,0,0],"y_dir":[0,0,1]}
P={ # name: (expression, comment)
 'tilt':('30 deg','Kode Dot over the horizontal'),
 'cx':('95 mm','lower back corner of the Kode Dot, forward'), 'cz':('29 mm','and up'),
 'dot_w':('46.6 mm','Kode Dot, renders-3d'), 'dot_l':('77.04 mm','Kode Dot'), 'dot_t':('19.5 mm','Kode Dot'),
 'sunk':('15 mm','how deep the Kode Dot goes in the body'),
 'wall':('2.4 mm','printed wall'), 'top_w':('59.4 mm','body width, between the arms'), 'pod_w':('67 mm','body width where the motors are, inside'), 'pod_t':('47.6 mm','top of the motors\' housing'),
 'under':('9 mm','under the body, in front'), 'belly':('20.4 mm','under the body, below the motors'),
 'front':('118 mm','front of the body, at its foot'), 'back':('19 mm','from the drive axle to the back'),
 'axle':('34.46 mm','axle height: the wheel radius'),
 'motor_face':('30 mm','from the middle to the outer face of each motor'),
 'spine':('22 mm','motor bracket, between the motors'),
 'plug_w':('15 mm','slot for the USB-C plug: 12.35 mm at most by its standard'),
 'px':('24 mm','lift axle, forward'), 'pz':('54.4 mm','lift axle, up'),
 'arm_in':('30.4 mm','from the middle to the arms'), 'arm_t':('3.5 mm','arm thickness'),
 'fork_x':('130 mm','back of the fork plate'),
 'tine_in':('20 mm','from the middle to the inner face of a tine'), 'tine_t':('5 mm','tine thickness'), 'tine_l':('45 mm','tine length'),
 'lug_x':('27 mm','from the fork to the notch'), 'lug_r':('2.5 mm','radius of the lugs of what it lifts'),
 'foot':('111.5 mm','the smooth foot, forward'),
 'lean':('8 deg','the nose leans back, and the distance sensor looks up with it'),
 'tof':('16 mm','distance sensor, up'),
 'eyes':('88 mm','the sensor eyes, forward'), 'eye':('5 mm','line sensor over the floor'),
}
def pt(s,d):  # a point of the side view: s along the Kode Dot from its bottom, d behind its back
    return [f"cx - ({s})*cos(tilt) - ({d})*sin(tilt)", f"cz + ({s})*sin(tilt) - ({d})*cos(tilt)"]
with sc.session() as d:
    c=d.cmd
    def run(cmd,**p):
        r=d.call(cmd,**p)
        if isinstance(r,dict) and (r.get('errors') or r.get('failing')): print('!!',cmd,p.get('name'),str(r.get('errors') or r.get('failing'))[:300])
        return r
    for n,(e,k) in P.items(): run('parameters.add',name=n,expression=e,comment=k,**({'unit':'deg'} if n in('tilt','lean') else {}))
    def prism(name,pts,width=None,op='new',body=None,y0=None,y1=None,targets=None,plane=None):
        pl=dict(plane or XZ)
        run('sketch.create',plane=pl,name=name+' sketch',**({'offset':f"-({y1})"} if y1 is not None else {}))
        run('sketch.line',points=pts,closed=True)
        run('sketch.finish')
        kw=dict(distance=width,direction='symmetric') if width else dict(distance=f"({y1})-({y0})",direction='positive')
        if op in('cut','join') : kw['targets']=targets or [body]
        r=run('solid.extrude',sketch=name+' sketch',operation=op,name=name,**kw)
        return r
    def mk(name,r):
        b=(r.get('created_bodies') or r.get('bodies') or [None])[0]
        if b and b!=name: run('body.rename',body=b,name=name)
    def cyl(name,base,axis,dia,h,op,body,new=None):
        kw=dict(targets=[body]) if op!='new' else dict(body_name=new or name)
        return run('solid.cylinder',diameter=dia,height=h,base=base,axis=axis,operation=op,name=name,**kw)
    def box(name,corner,l,w,h,op,body=None):
        kw=dict(targets=[body]) if op!='new' else dict(body_name=body or name)
        return run('solid.box',length=l,width=w,height=h,corner=corner,operation=op,name=name,**kw)
    def fil(name,body,pts,r):
        try: return run('solid.fillet',edges=pts,radius=r,body=body,name=name)
        except Exception as e: print('fillet',name,str(e)[:260])
    T=math.radians(30); C,S=math.cos(T),math.sin(T); N=lambda s_,d_:[95-s_*C-d_*S,29+s_*S-d_*C]
    UP=[-C,0,S]; OUTW=[S,0,C]
    def across(s_): # the plane across the Kode Dot at s: x to the left of the robot, y out of the screen
        o=N(s_,0); return {"origin":[o[0],0,o[1]],"x_dir":[0,1,0],"y_dir":OUTW}
    def slot(name,body,floor,w,s0,s1): # the U of the cable, its floor at @floor under the screen's plane
        r_=4; h=w/2; a=[[-h,40],[-h,floor+r_]]+[[-h+r_-r_*math.cos(t*math.pi/12),floor+r_-r_*math.sin(t*math.pi/12)] for t in range(1,7)]
        a+=[[-x,y] for x,y in reversed(a)]
        run('sketch.create',plane=across(s0),name=name+' sketch'); run('sketch.line',points=a,closed=True); run('sketch.finish')
        n=[UP[1]*0-0,0,0]
        for dr in('negative','positive'):
            pass
        run('solid.extrude',sketch=name+' sketch',operation='cut',targets=[body],name=name,distance=abs(s1-s0),direction='positive')
    # ---------- shell: all that is seen, open underneath
    TOP=lambda x:29+(95-x)*S/C+15/C   # the line of its front, as deep as the Kode Dot is sunk
    prof=[[-19,20.4],[53,20.4],[63,9],[118,9],[118-math.tan(math.radians(8))*(TOP(114.6)-9),TOP(114.6)],N(25,-15),N(32,-6.8),N(56,-6.8),N(62,0),N(71,0),[3,63.4],[-19,53]]
    r=prism('Shell',[["-back","belly"],["53","belly"],["63","under"],["front","under"],[str(prof[4][0]),str(prof[4][1])],pt(25,"-sunk"),pt(32,-6.8),pt(56,-6.8),pt(62,0),pt(71,0),['3','63.4'],['-back','53']],'top_w'); mk('Cradle',r)
    for i,rad in((0,1.2),(3,3),(4,7),(5,6),(6,6),(7,5),(9,3),(10,9),(11,9)): fil(f'Shell round {i}','Cradle',[[prof[i][0],0,prof[i][1]]],rad)
    for y in(29.7,-29.7): fil(f'Shell edge {y}','Cradle',[[15,y,63.4+12*(N(71,0)[1]-63.4)/(N(71,0)[0]-3)]],2.6)
    prism('Pods',[["-back","belly"],["53","belly"],["66","25"],["62.5","pod_t"],["-back","pod_t"]],'pod_w','join','Cradle')
    for y in(33.5,-33.5):
        fil(f'Pod corner {y}','Cradle',[[62.5,s_*31.5,47.6] for s_ in((1,) if y>0 else (-1,))],6)
        fil(f'Pod edge {y}','Cradle',[[20,y,47.6]],3)
    # inside: under the Kode Dot, all of the width
    prism('Hollow',[["-back+wall","belly-1"],["54","belly-1"],["64","under-1"],["106.3","under-1"],["106.3","under+2.6"],["101","22"],pt(-0.6,2.6),pt(69,2.6),["1","61.2"],["-11.5","53.4"],["-back+wall","46"]],'top_w-2*wall','cut','Cradle')
    prism('Pods inside',[["-back+wall","belly-1"],["53.8","belly-1"],["63.2","26.4"],["60.2","pod_t-1.6"],["-back+wall","pod_t-1.6"]],'pod_w-2*wall','cut','Cradle')
    for s in(1,-1): box(f'Clip room {s}',['8','30.5' if s>0 else '-32.4','31'],25.5,1.9,7,'cut','Cradle')
    # the Kode Dot's place: its outline, 0.35 mm all round
    o=N(0,0); w=23.3+.35; r_=4.8; b0=-.15
    a=[[w,140],[w,b0+r_]]+[[w-r_+r_*math.cos(t*math.pi/16),b0+r_-r_*math.sin(t*math.pi/16)] for t in range(1,9)]; a+=[[-x,y] for x,y in reversed(a)]
    run('sketch.create',plane={"origin":[o[0],0,o[1]],"x_dir":[0,1,0],"y_dir":UP},name='Dot place sketch'); run('sketch.line',points=a,closed=True); run('sketch.finish')
    run('solid.extrude',sketch='Dot place sketch',operation='cut',targets=['Cradle'],name='Dot place',distance=45,direction='positive')
    slot('Cable slot','Cradle',7.6,15,4.8,-60)
    for y in(7.5,-7.5): fil(f'Slot rim {y}','Cradle',[[108,y,TOP(108)]],1.8)
    # the axles and the servo's shaft go in from below
    for s in(1,-1):
        cyl(f'Axle hole {s}',["0",f"{s}*(pod_w/2-wall-2)","axle"],[0,s,0],11,8,'cut','Cradle')
        box(f'Axle way {s}',["-5.5","pod_w/2-wall-2" if s>0 else "-pod_w/2-4","belly-1"],11,8,"axle-belly+1",'cut','Cradle')
    cyl('Servo tower hole',["px","top_w/2-wall-1.5","pz"],[0,1,0],12.6,8,'cut','Cradle')
    cyl('Servo tower hole 2',["px-5.88","top_w/2-wall-1.5","pz"],[0,1,0],6.2,8,'cut','Cradle')
    for i,x in enumerate((8.5,-19.3)):
        cyl(f'Servo post {i}',[f"px+({x})","20.7","pz"],[0,1,0],4.8,"top_w/2-wall-20.7+0.4",'join','Cradle')
        cyl(f'Servo post hole {i}',[f"px+({x})","20","pz"],[0,1,0],1.7,6.4,'cut','Cradle')
    cyl('Idle pin',["px","-(top_w/2-1)","pz"],[0,-1,0],8,"arm_in-top_w/2+1+arm_t+0.3",'join','Cradle')
    cyl('Idle pin boss',["px","-19","pz"],[0,-1,0],11,"top_w/2-19-1",'join','Cradle')
    cyl('Idle pin hole',["px","-40","pz"],[0,1,0],2.6,16,'cut','Cradle')
    # screwed to the chassis from below
    box('Boss web',["-back+1","-1.5","belly+2.7"],4.5,3,11,'join','Cradle')
    for i,(x,y,z) in enumerate(((-11,0,'belly+2.7'),(70.5,23.8,'under+2.7'),(70.5,-23.8,'under+2.7'),(101.5,23.8,'under+2.7'),(101.5,-23.8,'under+2.7'))):
        cyl(f'Boss {i}',[str(x),str(y),z],'Z',7.4,11,'join','Cradle'); cyl(f'Boss hole {i}',[str(x),str(y),z],'Z',2.6,9,'cut','Cradle')
    # one door for all the wires, behind the module
    prism('Wire door',[["-10","49"],["-1.5","49"],["-1.5","75"],["-10","75"]],30,'cut','Cradle')
    for x in(-10,-1.5):
        for y in(15,-15): fil(f'Wire door round {x}{y}','Cradle',[[x,y,53+(x+19)*10.4/22-1.2]],2.3)
    # the distance sensor, sunk in the nose under the slot
    tl=math.radians(8); fx=118-7*math.tan(tl)
    F=lambda a,b:[str(fx+a*math.cos(tl)-b*math.sin(tl)),str(16+a*math.sin(tl)+b*math.cos(tl))]
    prism('Eye place',[F(-3.4,-5.4),F(4,-5.4),F(4,5.4),F(-3.4,5.4)],20.4,'cut','Cradle')
    prism('Eye wires',[F(-14,-2),F(-2,-2),F(-2,2),F(-14,2)],11,'cut','Cradle')
    ax=[math.cos(tl),0,math.sin(tl)]
    def eyehole(nm,a0,dia,h,body):
        for s in(1,-1): cyl(f'{nm} {s}',[F(a0,0)[0],f"{s}*8",F(a0,0)[1]],ax,dia,h,'cut',body)
    eyehole('Eye screw',-9,1.7,7,'Cradle')
    # the smooth foot, under the nose
    run('sketch.create',plane=XZ,name='Glide sketch')
    run('sketch.line',points=[["foot","0"],["foot+2.4","0.5"],["foot+3.9","1.8"],["foot+4.7","4"],["foot+4.9","6"],["foot+4.9","under+1"],["foot","under+1"]],closed=True); run('sketch.finish')
    run('solid.revolve',sketch='Glide sketch',axis={"origin":["foot",0,0],"dir":[0,0,1]},angle=360,operation='join',targets=['Cradle'],name='Glide')
    # ---------- chassis: the floor, and what holds the motors and the servo
    r=prism('Floor',[["-back+wall+0.3","belly"],["53.2","belly"],["63.2","under"],["106","under"],["106","under+2.4"],["64.3","under+2.4"],["54.3","belly+2.4"],["-back+wall+0.3","belly+2.4"]],'top_w-2*wall-0.6'); mk('Chassis',r)
    prism('Floor of the motors',[['-back+wall+0.3','belly'],['53.2','belly'],['53.2','belly+2.4'],['-back+wall+0.3','belly+2.4']],'pod_w-2*wall-0.6','join','Chassis')
    prism('Spine',[["-6.6","belly+1"],["45","belly+1"],["50","30"],["50","45"],["-6.6","45"]],'spine',op='join',body='Chassis')
    prism('Spine inside',[["-12","belly+3"],["55","belly+3"],["55","42.6"],["-12","42.6"]],'spine-2*2.2','cut','Chassis')
    for s in(1,-1):
        g=f"{s}*"; k='L' if s>0 else 'R'
        cyl(f'Shaft hole {k}',["0",g+"5","axle"],[0,s,0],8,8,'cut','Chassis')
        cyl(f'Nub hole {k}',["11.3",g+"8","axle"],[0,s,0],4.6,5,'cut','Chassis')
        for z in(8.75,-8.75): cyl(f'Motor screw {k}{z}',["20.6",g+"8",f"axle+({z})"],[0,s,0],3.2,5,'cut','Chassis')
        cyl(f'Eyes hole {k}',["eyes+10.5",g+"13.5","under-1"],'Z',1.7,9,'cut','Chassis')
        cyl(f'Eyes post {k}',["eyes+10.5",g+"13.5","under-0.2"],'Z',4.6,1,'join','Chassis')
        cyl(f'Eyes hole again {k}',["eyes+10.5",g+"13.5","under-1"],'Z',1.7,9,'cut','Chassis')
    box('Strap window',['27.7','-15','27.8'],22.8,30,14.4,'cut','Chassis')
    box('Wires in',['-6.6','-8.8','42'],11,17.6,4,'cut','Chassis')
    box('Eyes socket way',["eyes+10.7","-8","under-1"],5.6,16,5,'cut','Chassis')
    for x,y,z in((-11,0,'belly'),(70.5,23.8,'under'),(70.5,-23.8,'under'),(101.5,23.8,'under'),(101.5,-23.8,'under')): cyl(f'Way in {x}{y}',[str(x),str(y),z+'-1'],'Z',3.3,6,'cut','Chassis')
    # ---------- arms and fork (drawn lowered)
    ay0="arm_in"
    arm=[["px","pz+6.5"],["56","63.5"],["fork_x-7","41"],["fork_x","30"],["fork_x","7"],["fork_x-8","7"],["fork_x-8","27"],["fork_x-13","33.5"],["54","49.8"],["px","pz-6.5"]]
    for s,k in((1,'L'),(-1,'R')):
        pl=dict(XZ)
        y1=f"-({ay0})" if s<0 else f"{ay0}+arm_t"
        run('sketch.create',plane=pl,name=f'Arm {k} sketch',offset=f"-({y1})")
        run('sketch.line',points=arm,closed=True); run('sketch.finish')
        r=run('solid.extrude',sketch=f'Arm {k} sketch',operation='new',name=f'Arm {k}',distance='arm_t',direction='positive'); mk(f'Arm {k}',r)
        cyl(f'Arm boss {k}',["px",f"{s}*({ay0})","pz"],[0,s,0],13,'arm_t','join',f'Arm {k}')
        for i,p in enumerate(([56,63.5],[123,41],[130,30],[117,33.5],[54,49.8])): fil(f'Arm round {k}{i}',f'Arm {k}',[[p[0],s*32.15,p[1]]],(14,9,3,6,12)[i])
        for z in(15,24): cyl(f'Fork screw {k}{z}',["fork_x-4",f"{s}*({ay0}-1)",str(z)],[0,s,0],3.4,"arm_t+2",'cut',f'Arm {k}')
    cyl('Shaft bore',["px",f"{ay0}-1","pz"],[0,1,0],5.0,"1+2.2",'cut','Arm L')
    cyl('Shaft screw',["px",f"{ay0}-1","pz"],[0,1,0],2.4,"arm_t+3",'cut','Arm L')
    cyl('Idle bore',["px",f"-({ay0}-1)","pz"],[0,-1,0],8.4,"arm_t+3",'cut','Arm R')
    box('Fork plate',["fork_x",f"-({ay0}+arm_t)","7"],4,f"2*({ay0}+arm_t)",22,'new','Fork')
    for s,k in((1,'L'),(-1,'R')):
        y=f"{ay0}-12.2" if s>0 else f"-({ay0}-0.2)"
        box(f'Fork ear {k}',["fork_x-7.5",y,"10"],8,12,18,'join','Fork')
        for z in(15,24): cyl(f'Ear hole {k}{z}',["fork_x-4",f"{s}*({ay0}+1)",str(z)],[0,-s,0],2.6,11,'cut','Fork')
        y1="tine_in+tine_t" if s>0 else "-tine_in"
        prism(f'Tine {k}',[["fork_x+3","8"],["fork_x+4+tine_l-6","8"],["fork_x+4+tine_l","11"],["fork_x+4+tine_l","13"],["fork_x+4+lug_x+7","20"],["fork_x+3","26"]],op='join',body='Fork',y0=f"({y1})-tine_t",y1=y1)
        prism(f'Notch {k}',[["fork_x+4+lug_x-lug_r-0.4","30"],["fork_x+4+lug_x-lug_r-0.4","16"],["fork_x+4+lug_x-1.3","14.2"],["fork_x+4+lug_x+1.3","14.2"],["fork_x+4+lug_x+lug_r+0.4","16"],["fork_x+4+lug_x+lug_r+1.6","30"]],op='cut',body='Fork',y0=f"({y1})-tine_t-1",y1=f"({y1})+1")
    # window in the plate, so that the Dot sees over it and it weighs less
    prism('Fork window',[["fork_x-1","13"],["fork_x+5","13"],["fork_x+5","31"],["fork_x-1","31"]],36,'cut','Fork')
    # ---------- bought parts with no model of their own: only their size
    box('Line board',["eyes-2.5","-17","eye+2.2"],18.5,34,1.6,'new','Line sensor')
    for y in(-8,0,8): box(f'Eye {y}',["eyes-2.1",f"{y}-1.7","eye"],4.2,3.4,2.4,'join','Line sensor')
    box('Line socket',["eyes+11.2","-7.5","eye+3.6"],4.4,15,5.2,'join','Line sensor')
    for y in(-13.5,13.5): cyl(f'Line hole {y}',["eyes+10.5",str(y),"0"],'Z',2.2,20,'cut','Line sensor')
    have=[b['name'] for b in d.measure()['bodies']]
    prism('Eye board',[F(-3.2,-5.2),F(-1.6,-5.2),F(-1.6,5.2),F(-3.2,5.2)],20)
    run('body.rename',body=[b['name'] for b in d.measure()['bodies'] if b['name'] not in have][0],name='Distance sensor')
    prism('Eye chip',[F(-1.7,-1.25),F(-.1,-1.25),F(-.1,1.25),F(-1.7,1.25)],4.9,'join','Distance sensor')
    prism('Eye socket',[F(-6,-1.5),F(-3,-1.5),F(-3,1.5),F(-6,1.5)],10,'join','Distance sensor')
    eyehole('Eye hole',-5,2.2,8,'Distance sensor')
    # the Kode Dot by its outline, and a straight USB-C plug with its cable, for size
    w=23.3; r_=4.5
    a=[[w,77.04+.2],[w,.2+r_]]+[[w-r_+r_*math.cos(t*math.pi/16),.2+r_-r_*math.sin(t*math.pi/16)] for t in range(1,9)]; a+=[[-x,y] for x,y in reversed(a)]
    o=N(0,-.3)
    run('sketch.create',plane={"origin":[o[0],0,o[1]],"x_dir":[0,1,0],"y_dir":UP},name='Dot sketch'); run('sketch.line',points=a,closed=True); run('sketch.finish')
    have=[b['name'] for b in d.measure()['bodies']]
    run('solid.extrude',sketch='Dot sketch',operation='new',name='Dot solid',distance='dot_t',direction='positive')
    run('body.rename',body=[b['name'] for b in d.measure()['bodies'] if b['name'] not in have][0],name='Kode Dot')
    for nm,w_,t_,s0,s1 in(('Plug',12.35,6.5,0.4,-24),('Cable',3.6,3.6,-24,-50)):
        run('sketch.create',plane=across(s0),name=nm+' sketch'); run('sketch.line',points=[[-w_/2,12.3-t_/2],[w_/2,12.3-t_/2],[w_/2,12.3+t_/2],[-w_/2,12.3+t_/2]],closed=True); run('sketch.finish')
        have=[b['name'] for b in d.measure()['bodies']]
        run('solid.extrude',sketch=nm+' sketch',operation='new',name=nm,distance=s0-s1,direction='positive')
        run('body.rename',body=[b['name'] for b in d.measure()['bodies'] if b['name'] not in have][0],name=nm)
    r=d.call('inspect.interference',bodies=['Plug','Cable'],against=['Cradle','Chassis','Kode Dot','Fork','Distance sensor']); print('plug',[(i['a'],i['b'],round(i['volume_mm3'],2)) for i in r['interferences']])
    r=d.call('inspect.interference',bodies=['Plug'],against=['Cradle']); 
    json.dump({n:e for n,(e,_) in P.items()},open(OUT+'/params.json','w'))
    m=d.measure()
    for b in m['bodies']: run('file.export',path=f"{OUT}/{b['name'].replace(' ','_')}.stl",bodies=[b['name']],chord=0.02)
    for b in m['bodies']: print(b['name'],[round(x,1) for x in b['bbox']['min']+b['bbox']['max']],round(b.get('volume_mm3') or 0),'faces',b['faces'],b.get('closed'))
    ins=d.inspect_design(measure=False,sketches=False)
    for f in ins.get('features',ins.get('timeline',[])):
        if f.get('error') or f.get('warning'): print(f.get('name'),f.get('error'),f.get('warning'))
    run('file.save',path=OUT+'/stage1.sc')
    run('solid.remove',bodies=['Plug','Cable'])
    # ---------- the assembly: bought parts from renders-3d, weights and joints
    import math
    s2=math.sqrt(.5); L='/tmp/cad/lib/'
    before=set()
    def comp(name,bodies,parent='root'):
        run('component.create',name=name,parent=parent,activate=False,grounded=(name=='Body')); 
        if bodies: run('component.move_bodies',bodies=bodies,component=name)
    nb=lambda:[b['name'] for b in d.measure()['bodies']]
    prism('Module size',[pt("0.2+dot_l",-7.1),pt("0.2+dot_l+45.2",-7.1),pt("0.2+dot_l+45.2",-14),pt("0.2+dot_l",-14)],47)
    fresh=[n for n in nb() if n.startswith('Body')]; run('body.rename',body=fresh[0],name='Robotics')
    comp('Body',['Chassis','Cradle','Line sensor','Distance sensor','Kode Dot','Robotics'])
    comp('Arm',['Arm L','Arm R','Fork'])
    run('occurrence.ground',occurrence='Body:1',grounded=True)
    def step(name,f,x,y,z,o,keep=None):
        old=set(nb())
        m=[x[0],y[0],z[0],o[0],x[1],y[1],z[1],o[1],x[2],y[2],z[2],o[2]]
        r=run('file.insert_step',path=L+f,name=name,matrix=m,link=False)
        new=[n for n in nb() if n not in old]
        pass; return new
    bodies={}
    bodies['Motor L']=step('Motor L','tt-motor-dual-shaft.step',(0,0,-1),(-1,0,0),(0,1,0),(0,30,34.46))
    bodies['Motor R']=step('Motor R','tt-motor-dual-shaft.step',(0,0,1),(-1,0,0),(0,-1,0),(0,-30,34.46))
    bodies['Wheel L']=step('Wheel L','robot-car-wheel.step',(0,0,-1),(-1,0,0),(0,1,0),(0,60.7,34.46))
    bodies['Wheel R']=step('Wheel R','robot-car-wheel.step',(0,0,1),(-1,0,0),(0,-1,0),(0,-60.7,34.46))
    bodies['Servo']=step('Servo','kode-servo.step',(0,0,-1),(-1,0,0),(0,1,0),(24,.9,54.4))
    occ=[(o.get('name'),o.get('component')) for o in d.inspect_design(measure=False,sketches=False).get('occurrences',[])]; print(occ)
    MM={'Chassis':1.24,'Cradle':.8,'Arm L':1.24,'Arm R':1.24,'Fork':1.24}
    vol={b['name']:b for b in d.measure()['bodies']}
    dens={}
    for n,g in (('Chassis',1.24),('Cradle',1.24),('Arm L',1.24),('Arm R',1.24),('Fork',1.24),('Kode Dot',85/70.0),('Robotics',20/14.6),('Line sensor',2/1.418),('Distance sensor',1/.472)):
        run('material.create',name=f'{n} as built',density_g_cm3=round(g,4)); run('material.assign',bodies=[n],material=f'{n} as built')
    for b,col in (('Chassis','#26282b'),('Cradle','#26282b'),('Arm L','#26282b'),('Arm R','#26282b'),('Fork','#1f9fdb'),('Kode Dot','#f1ece1'),('Robotics','#1b1d1f'),('Line sensor','#1b3a2a'),('Distance sensor','#1b3a2a')): run('appearance.assign',bodies=[b],color=col)
    J=lambda **p: run('joint.as_built',**p)
    for m_ in('Motor L','Motor R','Servo'): J(type='rigid',a='Body',b=m_,name=m_+' fixed')
    at=lambda o,p,z:{"occurrence":o,"point":p,"z":z}
    J(type='revolute',a='Body',b='Wheel L',at=at('Body',[0,45,34.46],[0,1,0]),name='LeftWheel')
    J(type='revolute',a='Body',b='Wheel R',at=at('Body',[0,-45,34.46],[0,1,0]),name='RightWheel')
    J(type='revolute',a='Body',b='Arm',at=at('Body',[24,0,54.4],[0,-1,0]),name='Lift',limits=[[0,35]])
    vol={b['name']:b for b in d.measure()['bodies']}
    for c_,g in(('Motor L',30.6),('Motor R',30.6),('Servo',13.4),('Wheel L',23),('Wheel R',23)):
        v_=[n for n in bodies[c_] if vol[n].get('closed') and vol[n].get('volume_mm3')]
        run('material.create',name=c_+' as weighed',density_g_cm3=round(g/sum(vol[n]['volume_mm3'] for n in v_)*1000,4)); run('material.assign',bodies=v_,material=c_+' as weighed')
    pass
    from itertools import product
    t=__import__('time').time()
    servo_out=[n for n in bodies['Servo'] if (lambda b:b['faces'] in(54,105,51))(vol.get(n) or [x for x in d.measure()['bodies'] if x['name']==n][0])]
    A=['Chassis','Cradle','Arm L','Arm R','Fork','Kode Dot','Robotics','Line sensor','Distance sensor']
    r=d.call('inspect.interference',bodies=A); print('own',[(i['a'],i['b'],round(i['volume_mm3'],2),[round(q,1) for q in i['bbox']['min']+i['bbox']['max']]) for i in r['interferences']])
    B=bodies['Motor L']+bodies['Motor R']+bodies['Wheel L']+bodies['Wheel R']+servo_out
    r=d.call('inspect.interference',bodies=B,against=A); print('bought',[(i['a'],i['b'],round(i['volume_mm3'],2),[round(q,1) for q in i['bbox']['min']+i['bbox']['max']]) for i in r['interferences']]); print(round(__import__('time').time()-t,1),'s')
    r=d.call('assembly.mass_properties'); print([(g['mass'] or {}).get('mass_kg') and (round(g['mass']['mass_kg'],4),[round(q,1) for q in g['mass']['center_of_mass_mm']]) for g in r['groups']])
    M=['Arm L','Arm R','Fork']
    r=d.call('joint.sweep',joint='Lift',**{'from':0,'to':60},against=None) if False else d.call('joint.sweep',joint='Lift',occurrences=['Arm:1'],against=['Body:1','Wheel L:1','Wheel R:1'],report_gaps=False,step=15,**{'from':0,'to':60}); print('sweep',json.dumps(r)[:1500])
    json.dump(bodies,open(OUT+'/bodies.json','w'))
    run('file.save',path=OUT+'/robot-sigue-lineas.sc')
