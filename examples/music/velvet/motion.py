from pathlib import Path
import json,math,sys
# Input and output are detached editorial documents. Never edit a room in place.
if len(sys.argv)!=3:
 raise SystemExit("motion.py INPUT.json NEW.json")
doc=json.loads(Path(sys.argv[1]).read_text())
if doc["edit"]["titles"] or doc["edit"]["fps"] != 30 or len(doc["project"]["instruments"]) != 12:
 raise SystemExit("Expected a fresh Velvet project at 30 fps")
parts={p["instrument"]:p for p in doc["project"]["instruments"].values()}
titles=[]
ink='#140F10';paper='#FDECC6';orange='#FF5023';yellow='#FFDB38';blue='#4238EE';pink='#FFA7CF';mint='#70FFD5'
def keys(**channels):
 return [dict(property=k,at=t,value=round(val,6),easing='ease') for k,row in channels.items() for t,val in sorted(dict(row).items())]
def element(name,kind,c,r=.1,w=1,d=0,x=.5,y=.5,rot=0,speed=0,a=1,accent=None,**curves):
 return dict(id=name,kind=kind,x=x,y=y,size=r,color=c,accent=accent or c,width=w,detail=d,opacity=a,angle=rot,speed=speed,keys=keys(**curves))
def path(id,c,coords,r=.1,w=0,**kwargs):
 l=element(id,'path',c,r,w,**kwargs)
 l['nodes']=[dict(x=x,y=y) for x,y in coords]
 return l
def note_curve(part,r,amount=.2,lag=0,decay=6):
 points={0:r,N-1:r}
 for n in parts[part]['notes']:
  t=round(n['beat']*18.75)-A+lag
  if 0<=t<N:
   points[max(0,t-2)]=r
   points[min(N-1,t+decay)]=r
   points[t]=r*(1+n['velocity']*amount)
 return sorted(points.items())
def word(text,offset,length,y,size,c,py,ps,font='bold',x=.5,px=.5,dir=1):
 assert length>=11
 style=dict(font=font,align='center',shadow=False,portrait=dict(x=px,y=py,size=ps),
   keys=keys(x=[(0,x-dir*.052),(5,x+dir*.005),(9,x)],size=[(0,size*.8),(5,size*1.04),(9,size),(length-3,size),(length-1,size*.95)],opacity=[(0,.64),(3,1)]))
 titles.append(dict(id='vt-text-%03d'%len(titles),text=text,start=A+offset,duration=length,kind='title',x=x,y=y,size=size,color=c,background=False,style=style))
def scene(i,name,bg,fg):
 global A,N,L,index,main
 A=i*75;N=75;index=i;main=name
 L=[element('paper','fill',bg),element('print','grain',ink,1,.044,.5,speed=.35,accent=paper)]
def finish():
 assert len(L)<=16
 for l in L: assert len(l["keys"])<=64 and all(0<=k['at']<N for k in l['keys']),l
 titles.append(dict(id='vt-scene-%02d'%index,text=main,start=A,duration=N,kind='title',x=.5,y=.5,size=.1,color=ink,background=False,style=dict(motion=dict(design='composition',composition=dict(seed=index+7,layers=L)))))
gold='#F6BD58'; rust='#E34E31'; ruby='#720F1A'; deep='#260C13'; ink='#100D0E'; brass='#A36C33'; shade='#522127'
def label(top,base,fg=paper,small=gold):
 word(top,0,75,.135,min(.125,2.65/len(top)),fg,.211,min(.078,1.43/len(top)),'serif')
 word(base,6,69,.866,min(.039,2.4/len(base)),small,.787,min(.023,.74/len(base)),'mono',dir=-1)
def disc(id,c,r,inst=None,amp=.12,**kw):
 L.append(element(id,'disc',c,r,**kw,**(dict(size=note_curve(inst,r,amp)) if inst else {})))
def ring(id,c,r,w,d=1.,**kw):L.append(element(id,'ring',c,r,w,d,**kw))
def lines(i,c,r,y=0,w=.02,**kw):
 L.append(path(i,c,[(-1,y-w),(1,y-w),(1,y+w),(-1,y+w)],r,**kw))
def reel(idx,c,g,fac=1):
 # A six-spoke motor, each cutout independently animated.
 if idx: ring('rim',g,.29,.016,.96,speed=.18)
 disc('plate',c,.274,'kick',.046)
 if idx: ring('thin',g,.25,.008)
 hits=[round(n['beat']*18.75)-A for n in parts['snare']['notes'] if A<=round(n['beat']*18.75)<A+75]
 for i in range(6):
  theta=60*i
  ring('window%d'%i,ink,.167,.55,.092,rot=theta,speed=fac*.44)
  if idx==0:
   t=hits[-6:][i]
   ring('flash%d'%i,paper,.167,.55,.092,rot=theta,speed=fac*.44,opacity=[(0,0),(t-1,0),(t,1),(74,.57)])
 disc('hub',ink,.072,'snare',.22)
 if idx: ring('bore',g,.069,.058)
 if idx: disc('pin',g,.014)
def scope(c,g,part):
 for j in range(12):
  rad=.245-j*.011
  L.append(element('band-%s-%02d'%(part,j),'ring',c if j%4 else g,rad,.017,.63-j*.021,rot=16*j,speed=(j-6)*.132,size=note_curve(part,rad,.2,j//2)))
 disc('core',g,.071,part,.46)
def meter(bg,fg):
 for j in range(3):ring('dial'+str(j),[brass,fg,rust][j],.279-.018*j,.032,.998 if j!=2 else .24,rot=-119)
 for i in range(-3,4):
  L.append(path('tick'+str(i),fg if i<2 else rust,[(-.018,-1),(.018,-1),(.018,-.83),(-.018,-.83)],.224,rot=i*22))
 z=[(t, (v-1)*135-62) for t,v in note_curve('kick',1,.82,0,11)]
 L.append(path('needle',rust,[(-.015,.18),(.015,.18),(.006,-1),(-.006,-1)],.242,angle=z))
 disc('pivot',fg,.037);disc('bolt',bg,.019)
 word('VU',0,75,.622,.065,fg,.582,.043,'serif')
scene(0,'Velvet • take one',deep,paper);reel(0,rust,gold)
label('Velvet','P R O D U C E R    /    96 BPM');finish()
scene(1,'Piano • touch',paper,ink)
for i in range(7):
 u=(i-3)*.154
 h=[(0,1),(74,1)]
 for n in parts['piano']['notes']:
  t=round(n['beat']*18.75)-A
  if 0<=t<75 and {65:0,68:2,70:3}[n['key']]==i:h.extend([(max(0,t-1),1),(t,.61),(min(74,t+9),1)])
 L.append(path('ivory'+str(i),rust if len(h)>2 else ink,[(u-.072,-.59),(u+.072,-.59),(u+.072,.59),(u-.072,.59)],.404,opacity=[(t,(v-.5)*2)for t,v in h]))
for i in (0,1,3,4,5):
 u=(i-2.5)*.154;L.append(path('ebony'+str(i),gold,[(u-.03,-.61),(u+.03,-.61),(u+.03,.03),(u-.03,.03)],.404))
label('Play it soft.','01   /   PIANO    +    TOUCH',ink,ruby);finish()
scene(2,'Low end • 808',ink,gold);scope(rust,gold,'808');label('Go low.','02   /   SLIDING 808');finish()
scene(3,'Rhythm • drum skin',ruby,paper)
disc('shell',ink,.294,'kick',.12)
ring('hoop',gold,.269,.019)
disc('skin',paper,.222,'snare',.17)
for i in range(7):
 lines('wire'+str(i),rust,.207,(i-3)*.072,.009,angle=[(0,-45),(54,5),(74,44)],size=note_curve('snare',.21,.34,i//3))
label('Snap it back.','03   /   MAPLE SNARE');finish()
scene(4,'Guitar • offbeats',deep,gold)
for j in range(6):
 lines('string'+str(j),gold if j%2 else paper,.39,(j-2.5)*.133,.006+j*.002,angle=[(0,-30),(37,0),(74,30)],size=note_curve('guitar',.373,.18,j//2))
disc('plectrum',rust,.088,'guitar',.59)
L[-1]['keys']+=keys(x=[(0,.38),(34,.5),(74,.62)],y=[(0,.49),(14,.56),(34,.44),(48,.59),(74,.52)])
label('Find the gaps.','04   /   MUTED GUITAR');finish()
scene(5,'Swing • hats',gold,ink)
for i in range(12):
 x=.5+(i-5.5)*.063
 r=.116+.066*math.cos(i*.95)
 L.append(element('hat-'+str(i),'capsule',ruby if i%3==0 else ink,r,.127,1,x=x,rot=90,size=note_curve('hat',r,.78,i//2),angle=[(0,45),(25,90),(63,90),(74,135)]))
label('Let it swing.','05   /   HI-HATS',ink,ruby);finish()
scene(6,'Six strikes • snare',ink,gold)
strike=[round(n['beat']*18.75)-A for n in parts['snare']['notes'] if 27.25<=n['beat']<28]
assert len(strike)==6
for i,t in enumerate(strike):
 x=.5+(i-2.5)*.13
 L.append(element('slot-%s'%i,'capsule',shade,.153,.29,1,x=x,rot=90))
 L.append(element('roll-%s'%i,'capsule',gold if i%2 else rust,.153,.29,1,x=x,rot=90,opacity=[(0,0),(t-1,0),(t,1)],size=[(0,.015),(t-1,.015),(t,.19+i*.015),(min(t+4,74),.16+i*.01)]))
disc('tom',paper,.058,'tom',1.12)
L[-1]['keys']+=keys(x=[(0,.175),(37,.175),(44,.435),(50,.825),(60,.825)],opacity=[(0,1),(51,1),(59,0)])
label('Six hits.','06   /   SNARE ROLL    •    1/32');finish()
scene(7,'Downbeat • bloom',ruby,gold)
for i in range(12):
 L.append(path('petal'+str(i),paper if i%2 else gold,[(0,0),(-.18,-.61),(0,-1),(.18,-.61)],.245,rot=30*i,speed=.24,size=note_curve('kick' if i%2 else 'piano',.24,.41,i%3)))
disc('heart',ink,.098,'snare',.4);disc('heart-pin',rust,.032)
label('All in.','07   /   FULL MIX');finish()
scene(8,'Stereo • stage',ink,gold)
for s in (-1,1):
 for i in range(6):
  ring('pan%d-%d'%(s,i),rust if s==1 else gold,.267-.032*i,.022,.88,rot=180*i,speed=s*.22,size=note_curve('piano' if s==1 else 'keys',.252-.032*i,.15,i),a=.82)
  L[-1]['keys']+=keys(x=[(0,.5),(16,.5+.158*s),(43,.5+.094*s),(74,.5+.19*s)])
label('Make room.','08   /   STEREO WIDTH');finish()
scene(9,'Level • needle',paper,ink);meter(paper,ink);label('Hold the peaks.','09   /   BUS COMPRESSION',ink,ruby);finish()
scene(10,'Reprise • motor',ink,ruby);reel(10,brass,paper,2);label('One timeline.','S O U N D    +    M O T I O N');finish()
scene(11,'Signature',deep,gold)
for i in range(9):
 ring('out'+str(i),rust if i%2 else gold,.278-.013*i,.013,.44,rot=40*i,speed=.24,size=[(0,.294),(12,.265+i*.009),(74,.274+i*.006)],opacity=[(0,1),(66,.74),(74,.12)])
word('Producer',0,75,.49,.121,paper,.5,.077,'serif')
word('MADE IN',5,70,.356,.036,gold,.416,.018,'mono')
word('VELVET    /    96 BPM',12,63,.895,.036,paper,.792,.022,'mono')
finish()
e=doc['edit']
e['name']='Velvet';e['titles']=titles;e['revision']+=1
doc['project']['name']='Velvet'
doc['project']['tabs'][0]['view'].update(zoom=6.21,tracks=[0,0])
with Path(sys.argv[2]).open('x') as output: json.dump(doc,output)
print(len(titles),'titles and scenes')
