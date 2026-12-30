import os
from pathlib import Path
import subprocess,sys,tempfile
import first_endpoint_setup as fixture
binary=str(Path(sys.argv[1] if len(sys.argv)>1 else 'target/debug/soulsteads-router').resolve())
with tempfile.TemporaryDirectory(prefix='router-reg-browser-',dir='/tmp') as directory:
 for width in (390,1280):
  root=Path(directory).resolve()/str(width)
  fixture.INFERENCE_PORT=fixture.unused_port();fixture.DASHBOARD_PORT=fixture.unused_port();fixture.ORIGIN=f'http://127.0.0.1:{fixture.DASHBOARD_PORT}'
  subprocess.run([binary,'setup','init',str(root),'--port',str(fixture.INFERENCE_PORT)],check=True,capture_output=True)
  with fixture.start(binary,root):
   subprocess.run(['node',str(Path(__file__).with_suffix('.mjs')),str(root/'dashboard/open-setup.html'),str(width)],check=True,timeout=45,env=os.environ.copy())
