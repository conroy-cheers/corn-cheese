"""Evidence-gated material-model comparison. Run --help for commands."""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import platform

import numpy as np
import scipy
from scipy.optimize import least_squares

import models

ROOT=Path(__file__).resolve().parent


def digest(path): return hashlib.sha256(Path(path).read_bytes()).hexdigest()
def save_json(path,value): Path(path).write_text(json.dumps(value,indent=2,allow_nan=False)+'\n')


def validate(data_dir):
    manifest=json.loads((data_dir/'manifest.json').read_text())
    path=data_dir/'measurements.csv'
    if digest(path)!=manifest['measurements_sha256']: raise ValueError('Measurement checksum changed; re-qualify data')
    if digest(data_dir/'calibration.json')!=manifest['calibration_sha256']: raise ValueError('Calibration checksum changed')
    with path.open() as stream:
        rows=list(csv.DictReader(stream))
    calibrations={c['id']:c for c in json.loads((data_dir/'calibration.json').read_text())['figures']}
    seen=set()
    for row in rows:
        d=manifest['datasets'][row['dataset']]
        if d['classification']!='quantitative_control' or not d['overlay_reviewed']: raise ValueError('Unqualified data')
        for k in ['x_original','x_si','value_si','temperature_K','px','py','digitization_log_half_width']:
            row[k]=float(row[k])
            if not np.isfinite(row[k]) or row[k]<=0: raise ValueError(f'Invalid {k}')
        if row['temperature_K']!=d['temperature_K']: raise ValueError('Temperature/cohort mismatch')
        c=calibrations[row['dataset']]
        x0,x1,y0,y1=c['axes_pixels'];lx0,lx1,ly0,ly1=c['axes_log10']
        expected_x=10**(lx0+(row['px']-x0)/(x1-x0)*(lx1-lx0))
        expected_y=10**(ly0+(y1-row['py'])/(y1-y0)*(ly1-ly0))
        if not np.isclose(row['x_original'],expected_x,rtol=1e-10) or not np.isclose(row['value_si'],expected_y,rtol=1e-10):
            raise ValueError('Coordinates and calibrated values disagree')
        if row['experimental_sd']!='':raise ValueError('This comparison requires a new uncertainty-weighting protocol for SD-bearing data')
        key=(row['dataset'],row['curve'],row['x_si'],row['strain'])
        if key in seen: raise ValueError('Duplicate marker, not an independent observation')
        seen.add(key)
        if row['observable'] in ('Gp','Gpp'):
            if row['value_unit']!='Pa' or row['x_unit']!='Hz' or row['x_si_unit']!='rad/s': raise ValueError('SAOS units')
            if not np.isclose(row['x_si'],2*np.pi*row['x_original']): raise ValueError('Hz/rad s conversion')
        elif row['observable']=='eta_b':
            row['strain']=float(row['strain']);row['time_s']=float(row['time_s'])
            if row['x_unit']!='1/s' or row['x_si_unit']!='1/s':raise ValueError('Extension rate units')
            if row['value_unit']!='Pa s' or not np.isclose(row['strain'],row['time_s']*row['x_si']): raise ValueError('Extension units/time')
            if abs(np.log10(row['x_original']/row['x_si']))>0.02: raise ValueError('Digitized rate disagrees with prescribed rate')
        else: raise ValueError('Unsupported observable')
    if len(rows)!=manifest['point_count']: raise ValueError('Point count mismatch')
    return rows,manifest


def unpack(x,n,family):
    v=10**np.asarray(x)
    g=v[:n];tau=v[n:2*n];solvent=v[2*n]
    q=v[2*n+1:] if len(v)>2*n+1 else np.zeros(n)
    if family=='fene_p': q=q+3
    return g,tau,solvent,q


def prediction(rows,x,n,family,cfg,refine=False):
    g,tau,solvent,q=unpack(x,n,family)
    if family=='linear_spectrum':
        gp,gpp=models.saos([r['x_si'] for r in rows],g,tau,solvent)
        return np.where([r['observable']=='Gp' for r in rows],gp,gpp)
    out=np.empty(len(rows))
    for rate in sorted(set(r['x_si'] for r in rows)):
        ix=[i for i,r in enumerate(rows) if r['x_si']==rate]
        out[ix]=models.biaxial([rows[i]['strain'] for i in ix],rate,g,tau,solvent,family,q,
                              rtol=cfg['rtol']/(10 if refine else 1),
                              max_strain_step=cfg['max_strain_step']/(2 if refine else 1))
    return out


def bounds(n,family,cfg):
    b=cfg['log10_bounds'];pairs=[b['G_Pa']]*n+[b['tau_s']]*n+[b['eta_s_Pa_s']]
    if family not in ('linear_spectrum','lodge_ucm'):
        pairs += [b[{'fene_p':'fene_p_b_minus_3','linear_ptt':'linear_ptt_epsilon','giesekus':'giesekus_alpha'}[family]]]*n
    return np.array(pairs).T


def weights(rows):
    curves=[r['curve'] for r in rows]
    return np.array([1/np.sqrt(curves.count(c)*len(set(curves))) for c in curves])


def metrics(rows,pred):
    actual=np.array([r['value_si'] for r in rows]);w=weights(rows)
    return dict(log10_rmse=float(np.linalg.norm(w*np.log10(pred/actual))),
                mean_absolute_relative_error=float(np.sum(w*w*abs(pred/actual-1))),
                max_absolute_relative_error=float(np.max(abs(pred/actual-1))))


def fit(rows,n,family,cfg,initial=None,starts=None):
    lo,hi=bounds(n,family,cfg);rng=np.random.default_rng(cfg['seed'])
    actual=np.array([r['value_si'] for r in rows]);w=weights(rows)
    def residual(x):
        try:
            y=prediction(rows,x,n,family,cfg)
            if not np.all(np.isfinite(y)) or np.min(y)<=0: raise ValueError('bad response')
            return w*np.log10(y/actual)
        except (ValueError,OverflowError,FloatingPointError):
            return np.full(len(rows),1e3)
    base=np.r_[np.full(n,3.),np.linspace(-1,2,n),1.]
    if len(lo)>len(base):base=np.r_[base,np.full(n,1. if family=='fene_p' else -1.5)]
    seeds=[np.clip(base,lo+1e-6,hi-1e-6)]
    if initial is not None: seeds[0]=np.clip(initial,lo+1e-6,hi-1e-6)
    count=cfg['starts'] if starts is None else starts
    seeds.extend(rng.uniform(lo,hi) for _ in range(count-1))
    fits=[]
    for seed in seeds:
        result=least_squares(residual,seed,bounds=(lo,hi),max_nfev=cfg['max_nfev'],
                             ftol=1e-7,xtol=1e-7,gtol=1e-7,diff_step=1e-4)
        if np.linalg.norm(result.fun)<100 and np.all(np.isfinite(result.fun)):
            fits.append(result)
    if not fits: raise ValueError(f'No valid fits for {family}')
    best=min(fits,key=lambda r:np.linalg.norm(r.fun))
    sv=np.linalg.svd(best.jac,compute_uv=False)
    def canonical(x):
        order=np.argsort(x[n:2*n]);x=x.copy()
        x[:n]=x[:n][order];x[n:2*n]=x[n:2*n][order]
        if len(x)>2*n+1:x[2*n+1:]=x[2*n+1:][order]
        return x
    near=[canonical(r.x) for r in fits if np.linalg.norm(r.fun)<=np.linalg.norm(best.fun)*1.05+1e-5]
    active=np.flatnonzero(np.minimum(best.x-lo,hi-best.x)<0.02).tolist()
    return best.x,dict(success=bool(best.success),message=best.message,nfev=int(best.nfev),
        valid_starts=len(fits),starts=count,jacobian_singular_values=sv.tolist(),
        jacobian_condition=float(sv[0]/max(sv[-1],1e-30)),bounds_active_indices=active,
        near_optimum_log10_parameter_span=np.ptp(near,axis=0).tolist(),
        multistart_objectives=[float(np.linalg.norm(r.fun)) for r in fits])


def compare(data_dir,output,cfg_path):
    rows,manifest=validate(data_dir);cfg=json.loads(cfg_path.read_text());output.mkdir(parents=True,exist_ok=True)
    jobs=[]
    saos=[r for r in rows if r['observable'] in ('Gp','Gpp')]
    for n in cfg['saos_modes']:
        jobs.append((f'saos_{n}mode','linear_spectrum',n,[r for r in saos if r['observable']=='Gpp'],
                     [r for r in saos if r['observable']=='Gp']))
    ext=[r for r in rows if r['observable']=='eta_b']
    for fam in cfg['extension_families']:
        for rate in sorted(set(r['x_si'] for r in ext)):
            jobs.append((f'{fam}_holdout_{rate:g}',fam,cfg['extension_modes'],
                         [r for r in ext if r['x_si']!=rate],[r for r in ext if r['x_si']==rate]))
    for _,_,_,train,test in jobs:
        keys={(manifest['datasets'][r['dataset']]['cohort'],r['temperature_K']) for r in train+test}
        if len(keys)!=1:raise ValueError('Cannot pool cohorts or temperatures')
    results=[];predictions=[]
    for name,family,n,train,test in jobs:
        print(f'Fitting {name}',flush=True)
        x,diag=fit(train,n,family,cfg)
        p=prediction(test,x,n,family,cfg)
        refinement=max(float(np.max(abs(prediction(subset,x,n,family,cfg,True)/prediction(subset,x,n,family,cfg)-1))) for subset in (train,test))
        if refinement>cfg['refinement_threshold']:raise ValueError(f'{name}: numerical refinement failed')
        g,tau,eta,q=unpack(x,n,family)
        sensitivity=[]
        # Perturb each whole training curve separately; never treat pixels as replicates.
        cases=[]
        for curve in sorted(set(r['curve'] for r in train)):
            for sign in [-1,1]:
                shifted=[dict(r,value_si=r['value_si']*10**(sign*r['digitization_log_half_width'] if r['curve']==curve else 0)) for r in train]
                cases.append((curve,'value',sign,shifted))
        if family=='linear_spectrum':
            # Calibration: 4 frequency decades across 624 pixels. Prescribed extension
            # rates are exact controls, so their x coordinates are not perturbed.
            for sign in [-1,1]:
                cases.append(('Gpp','frequency',sign,[dict(r,x_si=r['x_si']*10**(sign*3*4/624)) for r in train]))
        for curve,axis,sign,shifted in cases:
            sx,sd=fit(shifted,n,family,cfg,initial=x,starts=2)
            sensitivity.append(dict(curve=curve,axis=axis,sign=sign,test=metrics(test,prediction(test,sx,n,family,cfg)),
                                    parameters_log10=sx.tolist(),success=sd['success']))
        entry=dict(id=name,family=family,modes=n,cohort=manifest['datasets'][train[0]['dataset']]['cohort'],
                   temperature_K=train[0]['temperature_K'],parameters_log10=x.tolist(),
                   parameters=dict(G_Pa=g.tolist(),tau_s=tau.tolist(),eta_s_Pa_s=float(eta),shape=q.tolist()),
                   train=metrics(train,prediction(train,x,n,family,cfg)),holdout=metrics(test,p),
                   diagnostics=diag,refinement_max_relative=refinement,digitization_sensitivity=sensitivity,
                   train_curves=sorted(set(r['curve'] for r in train)),heldout_curves=sorted(set(r['curve'] for r in test)))
        results.append(entry)
        for role,subset in [('train',train),('holdout',test)]:
            for row,y in zip(subset,prediction(subset,x,n,family,cfg),strict=True):
                predictions.append(dict(run=name,role=role,curve=row['curve'],observable=row['observable'],
                    x_si=row['x_si'],strain=row['strain'],measured=row['value_si'],predicted=float(y),
                    residual=float(y-row['value_si']),relative_residual=float(y/row['value_si']-1)))
        save_json(output/'fits.partial.json',results)
    with (output/'predictions.csv').open('w',newline='') as f:
        w=csv.DictWriter(f,fieldnames=list(predictions[0]));w.writeheader();w.writerows(predictions)
    save_json(output/'run.json',dict(schema_version=1,physical_model_winner=None,
        scope='conditional proxy-cohort comparison; not validation of whole-milk mozzarella or strands',
        inputs={str(p.relative_to(ROOT)) if p.is_relative_to(ROOT) else str(p):digest(p) for p in [data_dir/'manifest.json',data_dir/'measurements.csv',data_dir/'calibration.json',cfg_path,ROOT/'models.py',ROOT/'compare.py']},
        environment=dict(python=platform.python_version(),numpy=np.__version__,scipy=scipy.__version__,
                         flake_lock_sha256=digest(ROOT.parents[1]/'flake.lock')),
        config=cfg,results=results))
    (output/'fits.partial.json').unlink()
    report(output)


def report(output):
    import matplotlib
    matplotlib.use('Agg')
    import matplotlib.pyplot as plt
    run=json.loads((output/'run.json').read_text())
    with (output/'predictions.csv').open() as stream:
        data=list(csv.DictReader(stream))
    lines=['# Conditional material-test results','',run['scope'],
        '', 'No physical model winner is declared. Errors below are predictions of whole held-out curves.',
        '', '| Fit | Train log RMSE | Holdout log RMSE | Holdout mean relative error | Active bounds | Jacobian condition |',
        '|---|---:|---:|---:|---|---:|']
    for r in run['results']:
        d=r['diagnostics'];lines.append(f"| {r['id']} | {r['train']['log10_rmse']:.3f} | {r['holdout']['log10_rmse']:.3f} | {100*r['holdout']['mean_absolute_relative_error']:.1f}% | {d['bounds_active_indices']} | {d['jacobian_condition']:.2g} |")
    lines += ['', 'SAOS entries are the shared linear limit of FENE-P, affine linear PTT, Giesekus and Maxwell/Lodge. Shape parameters are unidentifiable from SAOS.',
              '', 'Extension fits use one mode. Two nonlinear modes are gated out: only eight training values per fold and no matched linear spectrum at 45 C.',
              '', 'Solvent viscosity is an effective continuum parameter, not a measurement of separated fat. Active bounds, singular Jacobians or large multistart spans prevent treating fit parameters as identified material constants.',
              '', 'Digitization sensitivity refits and individual residuals are in run.json and predictions.csv. Digitization bounds are not experimental confidence intervals.']
    (output/'summary.md').write_text('\n'.join(lines)+'\n')
    fig,axes=plt.subplots(1,2,figsize=(11,4.5))
    for r in run['results']:
        rr=[p for p in data if p['run']==r['id'] and p['role']=='holdout']
        if r['family']=='linear_spectrum':
            xx=np.array([float(p['x_si']) for p in rr])/(2*np.pi);yy=[float(p['predicted']) for p in rr]
            axes[0].loglog(xx,yy,label=f"{r['modes']} mode prediction")
            if r['modes']==1:axes[0].loglog(xx,[float(p['measured']) for p in rr],'ko',label="Measured G′")
    axes[0].set(xlabel='Frequency (Hz)',ylabel='Storage modulus (Pa)',title='70°C: fit G″, predict entire G′ curve')
    axes[0].legend(fontsize=8)
    for family in run['config']['extension_families']:
        rr=[r for r in run['results'] if r['family']==family]
        axes[1].plot([float(r['heldout_curves'][0][5:]) for r in rr],
                     [100*r['holdout']['mean_absolute_relative_error'] for r in rr],'o-',label=family)
    axes[1].set(xscale='log',xlabel='Held-out biaxial rate (1/s)',ylabel='Mean absolute relative error (%)',title='45°C: predict entire held-out rate')
    axes[1].legend(fontsize=8)
    fig.suptitle('Model mozzarella — conditional comparisons, not target-cheese validation')
    fig.tight_layout();fig.savefig(output/'comparison.png',dpi=160);plt.close(fig)
    print(output/'summary.md',flush=True)


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('command',choices=['validate-data','compare','report'])
    p.add_argument('--data',type=Path,default=ROOT/'data');p.add_argument('--output',type=Path,default=ROOT/'results')
    p.add_argument('--config',type=Path,default=ROOT/'config.json');a=p.parse_args()
    try:
        if a.command=='validate-data': print(f'Validated {len(validate(a.data)[0])} qualified measurements')
        elif a.command=='compare':compare(a.data,a.output,a.config)
        else:report(a.output)
    except (ValueError,KeyError,OSError) as e:p.exit(1,f'{e}\n')
