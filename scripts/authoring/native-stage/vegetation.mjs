// Indexed geometry for static forests. All dimensions are in scene units.
// Detail is chosen when authoring the tile. Playback needs no tree objects.
export function conifer(tile, {base, height, seed, color, tiers=7, branches=7}) {
  if(!Number.isInteger(tiers)||tiers<2||tiers>12 ||
     !Number.isInteger(branches)||branches<3||branches>12||
     !Number.isFinite(height)||height<=0||!Number.isFinite(seed))
    throw RangeError('Invalid conifer dimensions')
  let state=(seed*4294967296)>>>0
  const rand=()=>((state=(Math.imul(1664525,state)+1013904223)>>>0)/4294967296)
  const [x,y,z]=base, lean=height*(rand()-.5)*.09
  const radius=height*(.115+.096*rand())
  const stem=[72,47,30]
  const ring=(h,r)=>Array.from({length:5},(_,i)=>{
    const a=i*2*Math.PI/5,c=Math.cos(a),s=Math.sin(a)
    return tile.point([x+r*c,y+h,z+r*s],stem,[c,0,s])
  })
  const bottom=ring(-height*.16,height*.022),top=ring(height*.46,height*.013)
  for(let i=0;i<5;i++){
    const j=(i+1)%5
    tile.indices.push(bottom[i],top[i],bottom[j],bottom[j],top[i],top[j])
  }
  for(let k=0;k<tiers;k++){
    const t=k/tiers, phase=rand()*Math.PI*2
    const width=radius*(1-t*.84)*(1-.21*rand())
    const tint=g=>color.map(c=>c*g)
    const h=.09+.82*t
    const apex=tile.point([x+lean*t,y+height*Math.min(1,h+2.4/tiers),z],
      tint(1.12+.3*t),[0,1,0])
    const tips=[]
    for(let i=0;i<branches*2;i++){
      const a=phase+Math.PI*(i+.26*rand())/branches
      const c=Math.cos(a),s=Math.sin(a),outer=i%2===0
      const r=width*(outer?.76+.45*rand():.34+.17*rand())
      const rise=outer?-.04*rand():.05+.05*rand()
      tips.push(tile.point([x+lean*t+r*c,y+height*(h+rise),z+r*s],
        tint((outer?.88:.54)*(.86+.35*rand()+.22*t)),[.8*c,.6,.8*s]))
    }
    for(let i=0;i<tips.length;i++)tile.indices.push(apex,tips[(i+1)%tips.length],tips[i])
  }
}
