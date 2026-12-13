"""Exploratory spectrum ablations; preserves the original comparison unchanged."""
import argparse
import csv
import platform
import json
from pathlib import Path
import numpy as np
from scipy.optimize import least_squares
from scipy.special import exprel, gamma, hyp1f1
import compare

ROOT=Path(__file__).resolve().parent


def extension(rows, x, family):
    t=np.array([r['time_s'] for r in rows]);e=np.array([r['strain'] for r in rows]);rate=e/t
    if family.startswith('ucm_'):
        n=int(family[-1]);g=10**x[:n];tau=10**x[n:2*n];eta=10**x[-1]
        k=t[:,None]*(2*exprel(2*e[:,None]-t[:,None]/tau)+4*exprel(-4*e[:,None]-t[:,None]/tau))
        return k@g+6*eta
    v=10**x[0];a=x[1];eta=10**x[2]
    if family=='springpot_linear':factor=np.full(len(t),6.)
    elif family=='springpot_lodge':factor=2*hyp1f1(1-a,2-a,2*e)+4*hyp1f1(1-a,2-a,-4*e)
    else:raise ValueError(family)
    return v*t**(1-a)/gamma(2-a)*factor+6*eta


def spectrum(rows,x,family):
    w=np.array([r['x_si'] for r in rows]);v=10**x[0];a=x[1]
    z=v*(1j*w)**a
    if family=='fractional_maxwell':
        eta=10**x[2];z=1/(1/z+1/(eta*1j*w))
    else:z+=10**x[2]*1j*w
    return np.where([r['observable']=='Gp' for r in rows],z.real,z.imag)


def fit(train,family,fun,seed=20260905,starts=24):
    if family.startswith('ucm_'):
        n=int(family[-1]);lo=np.r_[np.full(n,-1.),np.full(n,-3.),-3.];hi=np.r_[np.full(n,7.),np.full(n,5.),5.]
        base=np.r_[np.full(n,2.),np.linspace(0,3,n),2.]
    else:lo=np.array([-1.,.01,-3.]);hi=np.array([7.,.99,7.]);base=np.array([3.,.5,3.])
    y=np.array([r['value_si'] for r in train]);w=compare.weights(train);rng=np.random.default_rng(seed)
    out=[]
    for x in [base]+[rng.uniform(lo,hi) for _ in range(starts-1)]:
        f=least_squares(lambda x:w*np.log10(fun(train,x,family)/y),x,bounds=(lo,hi),max_nfev=1500,ftol=1e-10,xtol=1e-10,gtol=1e-10)
        out.append(f)
    f=min(out,key=lambda f:np.linalg.norm(f.fun));sv=np.linalg.svd(f.jac,compute_uv=False)
    return f.x,dict(converged=bool(f.success),condition=float(sv[0]/max(sv[-1],1e-30)),lower_bounds=lo.tolist(),upper_bounds=hi.tolist(),active=np.flatnonzero(np.minimum(f.x-lo,hi-f.x)<.02).tolist(),objectives=[float(np.linalg.norm(v.fun)) for v in out])


def run(output):
    rows,m=compare.validate(ROOT/'data');result=[];points=[]
    ext=[r for r in rows if r['observable']=='eta_b'];saos=[r for r in rows if r['observable']!='eta_b']
    for family in ['ucm_1','ucm_2','springpot_linear','springpot_lodge']:
        for rate in [.001,.01,.1]:
            train=[r for r in ext if r['x_si']!=rate];test=[r for r in ext if r['x_si']==rate]
            x,d=fit(train,family,extension)
            for r,y in zip(test,extension(test,x,family),strict=True):
                points.append(dict(family=family,heldout_rate=rate,time_s=r['time_s'],strain=r['strain'],measured=r['value_si'],predicted=float(y),relative_residual=float(y/r['value_si']-1)))
            result.append(dict(family=family,heldout_rate=rate,training_time_range_s=[min(r['time_s'] for r in train),max(r['time_s'] for r in train)],parameters=x.tolist(),diagnostics=d,train=compare.metrics(train,extension(train,x,family)),holdout=compare.metrics(test,extension(test,x,family))))
    for family in ['springpot_solvent','fractional_maxwell']:
        train=[r for r in saos if r['observable']=='Gpp'];test=[r for r in saos if r['observable']=='Gp']
        x,d=fit(train,family,spectrum)
        result.append(dict(family=family,heldout_observable='Gp',parameters=x.tolist(),diagnostics=d,train=compare.metrics(train,spectrum(train,x,family)),holdout=compare.metrics(test,spectrum(test,x,family))))
    cfg=json.loads((ROOT/'config.json').read_text());cfg['starts']=24;cfg['max_nfev']=1500
    joint=[]
    for n in [1,2,3]:
        x,d=compare.fit(saos,n,'linear_spectrum',cfg)
        joint.append(dict(modes=n,parameters_log10=x.tolist(),diagnostics=d,
                          descriptive_only=compare.metrics(saos,compare.prediction(saos,x,n,'linear_spectrum',cfg))))
    output.mkdir(parents=True,exist_ok=True)
    compare.save_json(output/'ablations.json',dict(scope='Exploratory relaxation-spectrum ablations; no additional experimental observations; not validation of a fractional mozzarella law',inputs={name:compare.digest(ROOT/name) for name in ['followup.py','compare.py','models.py','config.json','data/measurements.csv','data/manifest.json']},environment=dict(python=platform.python_version(),numpy=np.__version__,scipy=compare.scipy.__version__,flake_lock_sha256=compare.digest(ROOT.parents[1]/'flake.lock')),optimizer=dict(starts=24,max_nfev=1500,seed=20260905,objective='equal-curve-weighted squared log10 residuals'),results=result,joint_saos_descriptive_fits=joint))
    with (output/'predictions.csv').open('w',newline='') as f:
        w=csv.DictWriter(f,fieldnames=list(points[0]));w.writeheader();w.writerows(points)
    plot(output,result,ext)
    for j in joint:print('JOINT SAOS, not holdout',j['modes'],j['descriptive_only'])
    for r in result:print(r['family'],r.get('heldout_rate','Gp'),round(100*r['holdout']['mean_absolute_relative_error'],2),r['parameters'],r['diagnostics']['condition'])

def plot(output,results,ext):
    import matplotlib
    matplotlib.use('Agg')
    import matplotlib.pyplot as plt
    fig,axes=plt.subplots(1,3,figsize=(13,4.6))
    labels={'ucm_1':'One-mode UCM','ucm_2':'Two-mode UCM','springpot_lodge':'Power-law Lodge memory'}
    for ax,rate in zip(axes,[.001,.01,.1],strict=True):
        test=sorted([r for r in ext if r['x_si']==rate],key=lambda r:r['time_s'])
        t=np.geomspace(test[0]['time_s'],test[-1]['time_s'],120)
        dense=[dict(time_s=float(v),strain=float(rate*v)) for v in t]
        for family,label in labels.items():
            r=next(r for r in results if r['family']==family and r.get('heldout_rate')==rate)
            ax.loglog(t,extension(dense,np.array(r['parameters']),family),label=label)
        ax.loglog([r['time_s'] for r in test],[r['value_si'] for r in test],'ko',label='Measured holdout')
        lo,hi=r['training_time_range_s']
        if lo>t[0]:ax.axvspan(t[0],lo,color='grey',alpha=.15)
        if hi<t[-1]:ax.axvspan(hi,t[-1],color='grey',alpha=.15)
        ax.set(xlabel='Elapsed time (s)',title=f'Held-out rate {rate:g} /s')
    axes[0].set_ylabel('Biaxial growth viscosity (Pa s)')
    axes[1].legend(fontsize=8)
    fig.suptitle('Same 45°C proxy data; shaded times lie outside the training time range')
    fig.tight_layout();fig.savefig(output/'extension-ablations.png',dpi=160);plt.close(fig)


if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('--output',type=Path,default=ROOT/'results/followup');run(p.parse_args().output)
