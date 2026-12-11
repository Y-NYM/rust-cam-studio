from pathlib import Path
import json,sys
from PIL import Image,ImageOps,ImageChops,ImageStat
root=Path(sys.argv[1]);results={}
for entry in ['back','front','back-portrait','front-portrait','back-video','front-video']:
    if not (root/(entry+'.json')).is_file():continue
    facing=entry.split('-')[0]
    meta=json.loads((root/(entry+'.json')).read_text());size=(meta['width'],meta['height'])
    preview=Image.frombytes('RGBA',size,(root/(entry+'.rgba')).read_bytes()).transpose(Image.Transpose.FLIP_TOP_BOTTOM).convert('RGB')
    photo=ImageOps.exif_transpose(Image.open(root/(facing+'.jpg'))).convert('RGB')
    if facing=='front':photo=ImageOps.mirror(photo)
    photo=ImageOps.fit(photo,size,method=Image.Resampling.BILINEAR)
    preview.save(root/(entry+'-preview.png'));photo.save(root/(entry+'-photo.png'))
    scores={}
    for rotation in [0,90,180,270]:
        for mirror in [False,True]:
            target=photo.rotate(rotation)
            if mirror:target=ImageOps.mirror(target)
            error=sum(ImageStat.Stat(ImageChops.difference(preview.resize((64,64)),target.resize((64,64)))).mean)/3
            scores[f'{rotation}'+('-mirror' if mirror else '')]=error
    results[entry]={'scores':scores,'best':min(scores,key=scores.get),'aligned_error':scores['0']}
(root/'measurements.json').write_text(json.dumps(results,indent=2));print(json.dumps(results,indent=2))
for name,check in results.items():assert check['best']=='0',(name,check)
