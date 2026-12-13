"""Isothermal homogeneous material responses, independent of the pan solver.

Conformation convention: A_eq=I, L_ij=du_i/dx_j, G is small-strain modulus.
FENE-P f=(b-3)/(b-tr A); PTT is affine *linear* PTT, not exponential PTT.
"""
import numpy as np
from scipy.integrate import solve_ivp

FAMILIES = ('fene_p', 'linear_ptt', 'giesekus', 'lodge_ucm')


def relaxation(a, family, shape):
    eye = np.eye(3)
    d = a-eye
    if family == 'fene_p':
        gap = shape-np.trace(a)
        if gap <= 0:
            raise ValueError('FENE-P left finite-extension domain')
        return (shape-3)/gap*a-eye
    if family == 'linear_ptt':
        return (1+shape*np.trace(d))*d
    if family == 'giesekus':
        return d+shape*d@d
    if family == 'lodge_ucm':
        return d
    raise ValueError(f'Unknown family {family}')


def rhs(a, velocity_gradient, tau, family, shape):
    return velocity_gradient@a+a@velocity_gradient.T-relaxation(a,family,shape)/tau


def polymer_stress(a, modulus, family, shape):
    return modulus*(relaxation(a, family, shape) if family == 'fene_p' else a-np.eye(3))


def saos(omega, moduli, times, solvent):
    """Exact linear limit of every shortlisted family; no shape parameter is fitted."""
    z = np.asarray(omega)[:,None]*np.asarray(times)[None,:]
    gp = np.sum(np.asarray(moduli)*z*z/(1+z*z),axis=1)
    gpp = np.sum(np.asarray(moduli)*z/(1+z*z),axis=1)+solvent*np.asarray(omega)
    return gp, gpp


def biaxial(strains, rate, moduli, times, solvent, family, shapes,
            rtol=2e-6, max_strain_step=0.05):
    """L=diag(rate,rate,-2rate); eta_b=(sigma_rr-sigma_zz)/rate.

    Integrate in Hencky strain, using the two symmetry-independent diagonal
    entries per mode. The instrument's reported viscosity assumes perfect slip;
    this function deliberately makes that same assumption, not a specimen fit.
    """
    strains=np.asarray(strains); order=np.argsort(strains); target=strains[order]
    result=np.full(len(strains),6*solvent,dtype=float)
    for g,tau,q in zip(moduli,times,shapes,strict=True):
        def fun(e,a):
            ar,az=a
            if family=='fene_p':
                gap=q-2*ar-az
                if gap<=0: raise ValueError('FENE-P finite-extension boundary')
                f=(q-3)/gap; rr=f*ar-1; rz=f*az-1
            elif family=='linear_ptt':
                f=1+q*(2*ar+az-3); rr=f*(ar-1); rz=f*(az-1)
            elif family=='giesekus':
                rr=ar-1+q*(ar-1)**2; rz=az-1+q*(az-1)**2
            elif family=='lodge_ucm': rr=ar-1; rz=az-1
            else: raise ValueError(family)
            return [2*ar-rr/(rate*tau),-4*az-rz/(rate*tau)]
        sol=solve_ivp(fun,(0,float(target[-1])),[1.,1.],t_eval=target,
                      method='Radau',rtol=rtol,atol=rtol*0.01,max_step=max_strain_step)
        if not sol.success or np.min(sol.y)<=0: raise ValueError('Invalid material integration')
        ar,az=sol.y
        stress=g*(ar-az)
        if family=='fene_p': stress *= (q-3)/(q-2*ar-az)
        result[order] += stress/rate
    if not np.all(np.isfinite(result)) or np.min(result)<=0: raise ValueError('Invalid stress')
    return result
