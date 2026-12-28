"""Fresh private Router registration and preserved manual setup paths."""
import contextlib, html, http.client, json, os
from pathlib import Path
import re, socket, subprocess, sys, tempfile, time, urllib.parse
import first_endpoint_setup as fixture

binary = str(Path(sys.argv[1] if len(sys.argv)>1 else 'target/debug/soulsteads-router').resolve())
def port():
 with socket.socket() as s:s.bind(('127.0.0.1',0));return s.getsockname()[1]
def configure(root):
 fixture.INFERENCE_PORT=port();fixture.DASHBOARD_PORT=port();fixture.ORIGIN=f'http://127.0.0.1:{fixture.DASHBOARD_PORT}'
 subprocess.run([binary,'setup','init',str(root),'--port',str(fixture.INFERENCE_PORT)],check=True,capture_output=True)
def post_form(path, body, headers):
 with contextlib.closing(http.client.HTTPConnection('127.0.0.1',fixture.DASHBOARD_PORT,timeout=5)) as c:
  c.request('POST',path,body,headers);r=c.getresponse();return r.status,dict(r.getheaders()),r.read()
with tempfile.TemporaryDirectory(prefix='router-reg-',dir='/tmp') as d:
 root=Path(d).resolve()/'r'; configure(root)
 with fixture.start(binary,root):
  assert (root/'dashboard/open-setup.html').exists()
 with fixture.start(binary,root):
  launcher=root/'dashboard/open-setup.html'; assert launcher.stat().st_mode & 0o777 == 0o600
  content=launcher.read_text();ticket=html.unescape(re.search(r'name="ticket" value="([^"]+)"',content).group(1))
  body=urllib.parse.urlencode({'ticket':ticket});ok={'Origin':'null','Content-Type':'application/x-www-form-urlencoded'}
  for path,headers in [('/setup/open?x=1',ok),('/setup/open',{'Origin':'http://evil.invalid','Content-Type':'application/x-www-form-urlencoded'}),('/setup/open',{'Origin':'null','Content-Type':'application/json'})]:
   assert post_form(path,body,headers)[0]==403
  status,headers,page=post_form('/setup/open',body,ok);assert status==200 and ticket.encode() not in page and 'set-cookie' not in {x.lower() for x in headers}
  grant=re.search(rb'data-local-grant="([a-f0-9]{64})"',page).group(1).decode()
  assert not launcher.exists() and post_form('/setup/open',body,ok)[0]!=200
  assert fixture.request(fixture.DASHBOARD_PORT,'/dashboard/status')[0]==401
  result=fixture.manage('/dashboard/setup',{'code':grant,'username':'localowner','password':'long fixture passphrase'})
  assert result[0]==204,result
  assert fixture.manage('/dashboard/setup',{'code':grant,'username':'second','password':'long fixture passphrase'})[0] in (401,409,429)
  assert not (root/'dashboard/setup-code').exists()
 with fixture.start(binary,root):
  assert fixture.manage('/dashboard/login',{'username':'localowner','password':'long fixture passphrase'})[0]==204
  assert fixture.request(fixture.DASHBOARD_PORT,'/setup/open')[0]==403
 root=Path(d).resolve()/'manual';configure(root);os.environ['SOULSTEADS_ROUTER_REQUIRE_SETUP_CODE']='1'
 try:
  with fixture.start(binary,root):
   assert not (root/'dashboard/open-setup.html').exists()
   code=(root/'dashboard/setup-code').read_text().strip()
   assert fixture.manage('/dashboard/setup',{'code':code,'username':'manualowner','password':'long fixture passphrase'})[0]==204
 finally:os.environ.pop('SOULSTEADS_ROUTER_REQUIRE_SETUP_CODE',None)
print('PASS fresh local launcher, no session on exchange, hostile/replay, restart/login and explicit setup code')
