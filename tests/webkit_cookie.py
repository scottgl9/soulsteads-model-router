"""Direct-loopback WebKit cookie compatibility remains session- and transport-scoped."""
from pathlib import Path
import os,subprocess,sys,tempfile,time
import first_endpoint_setup as f
binary=str(Path(sys.argv[1] if len(sys.argv)>1 else 'target/debug/soulsteads-router').resolve())
ua='Mozilla/5.0 (X11; Linux) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/60.5 Safari/605.1.15'
with tempfile.TemporaryDirectory(prefix='router-cookie-',dir='/tmp') as d:
 root=Path(d).resolve()/'r';f.INFERENCE_PORT=f.unused_port();f.DASHBOARD_PORT=f.unused_port();f.ORIGIN=f'http://127.0.0.1:{f.DASHBOARD_PORT}'
 subprocess.run([binary,'setup','init',str(root),'--port',str(f.INFERENCE_PORT)],check=True,capture_output=True)
 with f.start(binary,root):
  code=(root/'dashboard/setup-code').read_text().strip();headers={'Origin':f.ORIGIN,'User-Agent':ua}
  status,h,_=f.request(f.DASHBOARD_PORT,'/dashboard/setup','POST',{'code':code,'username':'fixture-owner','password':'fixture passphrase is long'},headers)
  assert status==204,status
  raw=h['Set-Cookie'];assert f'soulsteads-router-local-{f.DASHBOARD_PORT}=' in raw and 'HttpOnly' in raw and 'SameSite=Strict' in raw and 'Secure' not in raw
  cookie=raw.split(';',1)[0]
  assert f.request(f.DASHBOARD_PORT,'/dashboard/status',headers={'Cookie':cookie,'User-Agent':ua})[0]==200
  assert f.request(f.DASHBOARD_PORT,'/dashboard/status',headers={'Cookie':cookie,'User-Agent':'Chromium/140'})[0]==401
  token=cookie.split('=',1)[1]
  assert f.request(f.DASHBOARD_PORT,'/dashboard/status',headers={'Cookie':'soulsteads_router_dashboard='+token,'User-Agent':'Chromium/140'})[0]==401
  assert f.request(f.DASHBOARD_PORT,'/dashboard/status',headers={'Cookie':cookie,'User-Agent':ua,'X-Forwarded-For':'127.0.0.1'})[0]==401
  status,h,_=f.request(f.DASHBOARD_PORT,'/dashboard/logout','POST',{},headers|{'Cookie':cookie});assert status==204 and 'Max-Age=0' in h['Set-Cookie']
  assert f.request(f.DASHBOARD_PORT,'/dashboard/status',headers={'Cookie':cookie,'User-Agent':ua})[0]==401
with tempfile.TemporaryDirectory(prefix='router-cookie-proxy-',dir='/tmp') as d:
 root=Path(d).resolve()/'r';f.INFERENCE_PORT=f.unused_port();f.DASHBOARD_PORT=f.unused_port()
 subprocess.run([binary,'setup','init',str(root),'--port',str(f.INFERENCE_PORT)],check=True,capture_output=True)
 env=dict(os.environ, SOULSTEADS_ROUTER_DASHBOARD_PORT=str(f.DASHBOARD_PORT), SOULSTEADS_ROUTER_DASHBOARD_STATE_DIR=str(root/'dashboard'), SOULSTEADS_ROUTER_DASHBOARD_ORIGIN='https://router.example')
 child=subprocess.Popen([binary,'./config.yaml'],cwd=root,env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
 try:
  for _ in range(100):
   if (root/'dashboard/setup-code').exists():break
   time.sleep(.05)
  code=(root/'dashboard/setup-code').read_text().strip();headers={'Host':'router.example','Origin':'https://router.example','User-Agent':ua}
  status,h,_=f.request(f.DASHBOARD_PORT,'/dashboard/setup','POST',{'code':code,'username':'proxyowner','password':'fixture passphrase is long'},headers)
  assert status==204 and 'soulsteads_router_dashboard=' in h['Set-Cookie'] and 'Secure' in h['Set-Cookie']
 finally:
  child.terminate();child.wait(timeout=10)
print('PASS WebKit local cookie selection, cross-envelope denial, proxy/forwarded isolation and logout')
