"""Check Router app port and one-use launcher selection without a desktop."""
import os
from pathlib import Path
import shutil,subprocess,sys,tempfile
import first_endpoint_setup as f
binary=Path(sys.argv[1] if len(sys.argv)>1 else 'target/debug/soulsteads-router').resolve()
os.umask(0o077)
with tempfile.TemporaryDirectory(prefix='router-app-',dir='/tmp') as d:
 home=Path(d).resolve();os.environ['HOME']=str(home);os.environ['XDG_CONFIG_HOME']=str(home/'.config');os.environ['DISPLAY']=':99'
 root=home/'.soulsteads/router';root.parent.mkdir();b=home/'bin';b.mkdir()
 exe=b/'soulsteads-router';shutil.copyfile(binary,exe);exe.chmod(0o700)
 desktop_dir=home/'.soulsteads/bin';desktop_dir.mkdir()
 desktop=desktop_dir/'soulsteads-router-desktop';desktop.write_text('#!/bin/sh\nprintf "%s\\n" "$@"\n');desktop.chmod(0o700)
 f.INFERENCE_PORT=f.unused_port();f.DASHBOARD_PORT=f.unused_port();f.ORIGIN=f'http://127.0.0.1:{f.DASHBOARD_PORT}'
 subprocess.run([exe,'setup','init',root,'--port',str(f.INFERENCE_PORT)],check=True,capture_output=True)
 unit=home/'.config/systemd/user/soulsteads-router.service';unit.parent.mkdir(parents=True);unit.write_text('[Service]\nEnvironment="SOULSTEADS_ROUTER_DASHBOARD_PORT='+str(f.DASHBOARD_PORT)+'"\n')
 with f.start(str(exe),root):
  def run(*args):return subprocess.run([exe,'app',*args],capture_output=True,text=True,timeout=10)
  launcher=root/'dashboard/open-setup.html'
  result=run();assert result.returncode==0 and result.stdout.splitlines()==['--port',str(f.DASHBOARD_PORT),'--open-setup',str(launcher)],result.stderr
  other=f.DASHBOARD_PORT+1 if f.DASHBOARD_PORT<65535 else f.DASHBOARD_PORT-1
  result=run('--port',str(other));assert result.returncode==0 and result.stdout.splitlines()==['--port',str(other)]
  assert run('--port',str(other),'--open-setup',str(launcher)).returncode!=0
  legacy=home/'.config/soulsteads/desktop/router.port';legacy.parent.mkdir(parents=True);legacy.write_text(str(other)+'\n')
  assert run().stdout.splitlines()==['--port',str(f.DASHBOARD_PORT),'--open-setup',str(launcher)]
  preference=home/'.soulsteads/router/desktop.port';preference.write_text(str(other)+'\n')
  result=run();assert result.returncode==0 and result.stdout.splitlines()==['--port',str(other)]
  assert run('--open-setup',str(launcher)).returncode!=0
  preference.write_text(str(f.DASHBOARD_PORT));assert run().stdout.splitlines()==['--port',str(f.DASHBOARD_PORT),'--open-setup',str(launcher)]
  preference.write_text(str(other))
  result=run('--port',str(f.DASHBOARD_PORT));assert result.returncode==0 and result.stdout.splitlines()==['--port',str(f.DASHBOARD_PORT),'--open-setup',str(launcher)]
  preference.write_text('invalid');assert run().returncode!=0
  assert run('--port',str(f.DASHBOARD_PORT)).returncode==0
  preference.unlink()
  unit.unlink()
  subprocess.run([exe, 'service', 'install', '--user', '--private-executable',
                  '--dashboard-port', str(f.DASHBOARD_PORT)], check=True, capture_output=True, timeout=20)
  result = run()
  assert result.returncode == 0, result.stderr
  assert result.stdout.splitlines() == ['--port', str(f.DASHBOARD_PORT), '--open-setup', str(launcher)]
  original = unit.read_text()
  changed = original.replace(f'DASHBOARD_PORT={f.DASHBOARD_PORT}', f'DASHBOARD_PORT={other}')
  for prefix in ('ExecStart=', '  ExecStart = '):
   unit.write_text(changed.replace('ExecStart=', prefix))
   result = run()
   assert result.returncode != 0 and not result.stdout, prefix
  unit.write_text(original)
  archive, = (home / '.soulsteads/services/soulsteads-router').glob('*/*.service')
  archive.write_text('# changed')
  result = run()
  assert result.returncode != 0 and not result.stdout
 print('PASS Router custom port, automatic matching launcher, and mismatch refusal')
