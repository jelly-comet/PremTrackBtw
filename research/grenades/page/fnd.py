import numpy as np
T=np.dtype([('spot','<u4'),('yaw','<f4'),('x','<i2'),('y','<i2'),('z','<i2'),('ticks','<u2'),('pitch','<i2'),('loose','<u2'),('way','u1'),('bounces','u1')])
def load(p):
    A=np.fromfile(p,T);S=np.fromfile(p.rsplit('-',1)[0]+'.spots','<f4').reshape(-1,4)
    F={k:A[k] for k in('yaw','x','y','z','ticks','way','bounces','spot')}
    F['free']=F['way']<128;F['way']=F['way']&127
    F['pitch']=A['pitch']/np.float32(10);F['loose']=A['loose']/np.float32(10)
    for i,k in enumerate(('sx','sy','sz','hold')): F[k]=S[A['spot'],i]
    for k in'xyz': F[k]=F[k].astype(np.float32)
    return F
