"""Independent checks of the follow-up's analytic memory responses."""
import sys
from pathlib import Path
import unittest
import numpy as np
from scipy.integrate import quad
from scipy.special import gamma
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
import models
import followup


class FollowupChecks(unittest.TestCase):
    def test_analytic_ucm_matches_ode_for_one_and_two_modes(self):
        for rate in [.001,.01,.1]:
            strain=np.array([.01,.1,.5,.9]);rows=[dict(time_s=float(e/rate),strain=float(e)) for e in strain]
            for g,tau in [([300.],[20.]),([100.,500.],[.8,70.])]:
                x=np.log10(g+tau+[30.])
                expected=models.biaxial(strain,rate,g,tau,30.,'lodge_ucm',[0.]*len(g),rtol=1e-8)
                np.testing.assert_allclose(followup.extension(rows,x,f'ucm_{len(g)}'),expected,rtol=2e-6)

    def test_fractional_kernel_against_singular_quadrature(self):
        for a in [.15,.6,.95]:
            for t,e in [(0.1,.01),(10,.1),(900,.9)]:
                rate=e/t;v=400.;eta=20.
                # Algebraically weighted quadrature integrates s^-alpha explicitly.
                integral,_=quad(lambda s:2*np.exp(2*rate*s)+4*np.exp(-4*rate*s),0,t,
                                 weight='alg',wvar=(-a,0),epsabs=1e-9,epsrel=1e-10)
                expected=v*integral/gamma(1-a)+6*eta
                actual=followup.extension([dict(time_s=t,strain=e)],[np.log10(v),a,np.log10(eta)],'springpot_lodge')[0]
                self.assertAlmostEqual(actual/expected,1,places=9)

    def test_fractional_low_strain_and_spectrum_limits(self):
        rows=[dict(time_s=3.,strain=1e-8)]
        x=[3.,.6,1.]
        np.testing.assert_allclose(followup.extension(rows,x,'springpot_lodge'),followup.extension(rows,x,'springpot_linear'),rtol=1e-7)
        # Springpot G'/G'' = cot(pi alpha/2) when solvent tends to zero.
        rows=[dict(x_si=2.,observable=o) for o in ['Gp','Gpp']]
        gp,gpp=followup.spectrum(rows,[3.,.6,-20.],'springpot_solvent')
        self.assertAlmostEqual(gp/gpp,1/np.tan(.6*np.pi/2),places=12)


if __name__=='__main__':unittest.main()
