"""Exercise CLI parsing without contacting the user's desktop or service manager."""
import os
from pathlib import Path
import socket,subprocess,sys,tempfile
binary=str(Path(sys.argv[1] if len(sys.argv)>1 else 'target/debug/soulsteads-router').resolve())
with tempfile.TemporaryDirectory(prefix='router-cli-') as home:
 env=dict(os.environ,HOME=home);env.pop('DISPLAY',None);env.pop('WAYLAND_DISPLAY',None)
 def run(*args):return subprocess.run([binary,*args],env=env,capture_output=True,text=True,timeout=10)
 assert run('app','--help').returncode==0
 for args in [('app','--port','0'),('app','--port','1234','--port','2345'),('app','--open-setup','relative/open-setup.html'),('app','--unknown'),('service','uninstall'),('service','status','--bogus')]:
  assert run(*args).returncode!=0,args
 (Path(home)/'.soulsteads').mkdir(mode=0o700)
 with socket.socket() as sock:
  sock.bind(('127.0.0.1',0)); inference=sock.getsockname()[1]
 with socket.socket() as sock:
  sock.bind(('127.0.0.1',0)); dashboard=sock.getsockname()[1]
 env['XDG_CONFIG_HOME']=str(Path(home)/'.config')
 def permissive(*args):return subprocess.run([binary,*args],env=env,capture_output=True,text=True,timeout=10,preexec_fn=lambda:os.umask(0o002))
 setup=permissive('setup','init',str(Path(home)/'.soulsteads/router'),'--port',str(inference));assert setup.returncode==0,setup.stderr
 install=permissive('service','install','--user','--dashboard-port',str(dashboard));assert install.returncode==0,install.stderr
 unit=Path(home)/'.config/systemd/user/soulsteads-router.service'
 for path in [unit,unit.parent,unit.parent.parent,unit.parent.parent.parent]:
  assert path.stat().st_mode & 0o022 == 0, path
 print('PASS Router CLI parsing and safe fresh service files with umask 0002')
