"""Numerical/analytical checks only. These are NOT physical cheese controls."""
import sys
from pathlib import Path
import unittest

import numpy as np
from scipy.integrate import solve_ivp
from scipy.spatial.transform import Rotation

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
import models
import compare

CASES=[('fene_p',100.),('linear_ptt',.1),('giesekus',.2),('lodge_ucm',0.)]


def integrate(family,q,gradient,times,initial=None):
    def fun(t,y):return models.rhs(y.reshape(3,3),gradient(t),.4,family,q).ravel()
    sol=solve_ivp(fun,(0,float(times[-1])),np.eye(3).ravel() if initial is None else initial.ravel(),
                  t_eval=times,method='DOP853',rtol=1e-10,atol=1e-12,max_step=.025)
    if not sol.success:raise ValueError(sol.message)
    return sol.y.T.reshape(-1,3,3)


class MaterialChecks(unittest.TestCase):
    def test_equilibrium_and_superposed_rotation(self):
        qrot=Rotation.from_rotvec([.3,-.4,.8]).as_matrix()
        a=np.diag([1.2,.9,.95]);l=np.array([[.2,.7,0],[0,-.1,0],[0,0,-.1]])
        spin=np.array([[0,-.5,0],[.5,0,0],[0,0,0]])
        for family,q in CASES:
            np.testing.assert_allclose(models.rhs(np.eye(3),spin,.4,family,q),0,atol=1e-14)
            ar=qrot@a@qrot.T
            actual=models.rhs(ar,qrot@l@qrot.T+spin,.4,family,q)
            expected=qrot@models.rhs(a,l,.4,family,q)@qrot.T+spin@ar-ar@spin
            np.testing.assert_allclose(actual,expected,atol=1e-12)

    def test_small_strain_saos_and_relaxation(self):
        amplitude=1e-4;omega=2*np.pi;g=700.;tau=.4
        t=np.linspace(0,12,1201)
        def gradient(t):
            l=np.zeros((3,3));l[0,1]=amplitude*omega*np.cos(omega*t);return l
        gp,gpp=models.saos([omega],[g],[tau],0)
        for family,q in CASES:
            a=integrate(family,q,gradient,t)
            stress=np.array([models.polymer_stress(v,g,family,q)[0,1] for v in a])
            design=amplitude*np.array([np.sin(omega*t[-101:]),np.cos(omega*t[-101:])]).T
            recovered=np.linalg.lstsq(design,stress[-101:],rcond=None)[0]
            np.testing.assert_allclose(recovered,[gp[0],gpp[0]],rtol=1e-5)
            f=np.eye(3);f[0,1]=amplitude
            ar=integrate(family,q,lambda t:np.zeros((3,3)),t,f@f.T)
            ss=np.array([models.polymer_stress(v,g,family,q)[0,1] for v in ar])
            np.testing.assert_allclose(ss,g*amplitude*np.exp(-t/tau),atol=2e-8)

    def test_published_steady_shear_identities(self):
        # PTT: f^3-f^2=2 epsilon Wi^2; equilibrium-normalized FENE-P: 2 Wi^2/b.
        rate=3.;wi=rate*.4;g=700.;l=np.zeros((3,3));l[0,1]=rate
        for family,q in [('linear_ptt',.1),('fene_p',100.),('lodge_ucm',0.)]:
            c=.1 if family=='linear_ptt' else 1/100 if family=='fene_p' else 0
            roots=np.roots([1,-1,0,-2*c*wi*wi]);f=max(v.real for v in roots if abs(v.imag)<1e-10)
            a=integrate(family,q,lambda t:l,np.array([12.]))[-1]
            stress=models.polymer_stress(a,g,family,q)
            self.assertAlmostEqual(stress[0,1]/(g*wi/f),1,places=7)

    def test_biaxial_against_full_tensor_and_refinement(self):
        strain=np.array([.01,.1,.5,.9]);rate=.1;t=strain/rate
        l=np.diag([rate,rate,-2*rate])
        for family,q in CASES:
            a=integrate(family,q,lambda t:l,t)
            ss=np.array([models.polymer_stress(v,700,family,q) for v in a])
            expected=(ss[:,0,0]-ss[:,2,2])/rate+6*10
            actual=models.biaxial(strain,rate,[700],[.4],10,family,[q])
            fine=models.biaxial(strain,rate,[700],[.4],10,family,[q],rtol=2e-7,max_strain_step=.025)
            np.testing.assert_allclose(actual,expected,rtol=1e-4)
            self.assertLess(float(np.max(abs(fine/actual-1))),.01)
        # Small-rate biaxial Trouton ratio is SIX, not the uniaxial value three.
        for family,q in CASES:
            eta=models.biaxial([.01],1e-5,[700],[.4],10,family,[q])[0]
            self.assertLess(abs(eta/(6*(700*.4+10))-1),1e-4)

    def test_qualified_dataset_and_whole_rate_splits(self):
        rows,manifest=compare.validate(compare.ROOT/'data')
        self.assertEqual(len(rows),34)
        ext=[r for r in rows if r['observable']=='eta_b']
        for rate in [.001,.01,.1]:
            train=[r for r in ext if r['x_si']!=rate];test=[r for r in ext if r['x_si']==rate]
            self.assertEqual((len(train),len(test)),(8,4))
            self.assertFalse(set(r['curve'] for r in train)&set(r['curve'] for r in test))
        self.assertTrue(all(not d['target_cohort'] for d in manifest['datasets'].values()))


if __name__=='__main__':unittest.main()
