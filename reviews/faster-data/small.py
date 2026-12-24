# many small texts instead of one large
import sys,os
d=sys.argv[1]; os.makedirs(d,exist_ok=True)
w=lambda n,s: open(d+'/'+n,'w').write(s)
import random; r=random.Random(1)
w('lines.txt',''.join('GET /api/item %d 200 fast node%d\n'%(i,i%7) for i in range(20000)))
w('objs.txt',''.join('{"id":%d,"name":"user%d","tag":"x","ok":true}\n'%(i,i) for i in range(20000)))
w('words.tanda','let mut n = 0;\nfor l in read("lines.txt").lines() { n += l.words().len(); }\nn\n')
w('json_each.tanda','let mut n = 0;\nfor l in read("objs.txt").lines() { n += l.json().id.int(); }\nn\n')
w('json_typed_each.tanda','struct U { id: Int, name: Str, tag: Str, ok: Bool }\nlet mut n = 0;\nfor l in read("objs.txt").lines() { n += l.json::<U>().id; }\nn\n')
w('json_str_each.tanda','let mut n = 0;\nfor i in 0..20000 { n += "\\"ab\\"".json().str().len(); }\nn\n')
w('csv_each.tanda','struct U { id: Int, name: Str, tag: Str }\nlet mut n = 0;\nfor l in read("lines.txt").lines() { n += ("id,name,tag\\n5," + l + ",x\\n").csv::<U>()[0].id; }\nn\n')
w('jsonl.tanda','read("objs.txt").jsonl().len()\n')
