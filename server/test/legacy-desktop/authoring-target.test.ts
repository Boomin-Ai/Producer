import {it,expect} from 'vitest';
import {negotiateAuthoringTarget} from '../../../src/features/presentation/authoring/discovery';

it('intersects native and workspace features; unknown releases fail closed',()=>{
  const engine={version:'0.4.78',native:true,effects:['mask@1'],scene3d:false};
  const result=negotiateAuthoringTarget(engine,{revision:2,features:['core@1','mask@1','scene3d@1']});expect(result.features).toEqual(['core@1','mask@1']);
  expect(()=>negotiateAuthoringTarget({...engine,version:'0.4.76'},{revision:2,features:['core@1']})).toThrow(/verified/);
 });
