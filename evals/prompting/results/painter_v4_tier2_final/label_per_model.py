"""lab.py OUTSTEM files... : label with score.py's own label(), saving in its cache format; also ground/pace."""
import json,sys,random
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
sys.path[:0]=[str(Path('tier2_entropy').resolve()),str(Path('.').resolve())]
import score; from lib import records
from lib.providers import Call,ask_json,preflight
M='gemini-4-neon'; preflight([M])
rows=[r for f in sys.argv[2:] for r in records.latest(records.read(Path(f)),score.KEY) if not r.get('error')]
tax=json.loads(Path('results/painter_v3_tier2_combined/ground-pace-labels.json').read_text())['taxonomy']
def main_():
    for k in range(3):
        try: return score.label(rows,M,seed=k)
        except (ValueError,RuntimeError) as e: print('retry',e,flush=True)
def gp():
    o=sorted(rows,key=score.name); random.Random(1).shuffle(o)
    t='\n'.join(f'{a}:\n'+'\n'.join(f'- {k}: {v}' for k,v in d.items()) for a,d in tax.items())
    p='\n\n'.join(f'<plan number="{i}">\nGround: {r["opening"]["ground"]}\nWorking: {r["opening"]["working"]}\n</plan>' for i,r in enumerate(o,1))
    msg=f'Below are the ground and working plan of paintings, each with a number, in random order. For each choose exactly one category on each axis.\n\n{t}\n\nReply with one JSON object and nothing else, holding every number: {{"1": {{"hue": "...", "depth": "...", "surface": "...", "pace": "..."}}, "2": ...}}\n\n{p}'
    for k in range(3):
        try:
            g,_=ask_json(Call(M,'You sort descriptions of paintings into categories.',msg,'medium'))
            l={score.name(r):g[str(i)] for i,r in enumerate(o,1)}
            assert all(v[a] in tax[a] for v in l.values() for a in tax); return l
        except (ValueError,KeyError,AssertionError,RuntimeError) as e: print('gp retry',repr(e)[:100],flush=True)
with ThreadPoolExecutor(2) as x: a,b=x.submit(main_),x.submit(gp); a,b=a.result(),b.result()
json.dump({'main':{'labeler':M,'openings':{score.name(r):r['opening'] for r in rows},'labels':a},'gp':{'labeler':M,'taxonomy':tax,'labels':b}},open(sys.argv[1],'w'),ensure_ascii=False)
print('ok',sys.argv[1],len(a),len(b))
