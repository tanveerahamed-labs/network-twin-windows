"""Isolated test runtime assembled from signed UCRT64 packages. Never modifies the machine."""
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
import urllib.request


def check(ok,message):
    if not ok:
        raise RuntimeError(message)


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f,"sha256").hexdigest()


def provision(root):
    check(os.environ.get("GITHUB_REPOSITORY_ID")=="1509603043" and
          os.environ.get("RUNNER_ENVIRONMENT")=="github-hosted" and os.environ.get("RUNNER_OS")=="Windows"
          and os.environ.get("GITHUB_EVENT_NAME")=="workflow_dispatch"
          and root.drive=="C:" and root.resolve(strict=True)==root
          and re.fullmatch(r"ntw-(?:S[1-4]-verified|\d+)",root.name), "Hosted scratch directory required")
    base="https://repo.msys2.org/mingw/ucrt64/"
    pins=json.loads(Path(__file__).with_name("graphics-pins.json").read_bytes())
    check(pins["upstream"]==base and len(pins["packages"])==20, "Unexpected MSYS2 reference")
    scratch=root/"graphics-packages"
    scratch.mkdir()
    libraries=root/"mesa"
    libraries.mkdir()
    msys=Path("C:/msys64/usr")
    gpg=msys/"bin"/"gpgv.exe"
    key=msys/"share"/"pacman"/"keyrings"/"msys2.gpg"
    tools=[msys/"bin"/"bsdtar.exe",Path("C:/Windows/System32/tar.exe"),msys/"bin"/"tar.exe"]
    print("NT PROVIDER "+json.dumps(dict(keyring=key.is_file(),verifier=gpg.is_file(),
          archive_tools=[str(p)for p in tools if p.is_file()])),flush=True)
    check(key.is_file() and gpg.is_file(),"MSYS2 reference keyring and verifier are required")
    clean={k:v for k,v in os.environ.items() if not k.upper().startswith(("GITHUB_","ACTIONS_","RUNNER_"))}
    clean["PATH"]=str(msys/"bin")+os.pathsep+clean["PATH"]
    # The image ships an ASCII-armored public bundle. Import only that bundle into
    # an empty per-job directory. Never touch the user's keyrings or contact a key server.
    (scratch/"verify").mkdir()
    gnu=msys/"bin"/"gpg.exe"
    opts=[gnu,"--batch","--no-options","--no-autostart","--homedir","./verify",
          "--no-auto-key-retrieve","--no-default-keyring","--keyring","./verify/publisher.gpg"]
    setup=subprocess.run([*opts,"--import","/usr/share/pacman/keyrings/msys2.gpg"],
                         cwd=scratch,env=clean,capture_output=True,timeout=30)
    check(setup.returncode==0,"Public bundle import failed "+setup.stderr.decode(errors="replace")[-330:])
    print("NT PROVIDER "+json.dumps(dict(bundle=sha(key), format="MSYS2 packaged public keys")),flush=True)
    def get(name,size,digest):
        path=scratch/name
        for attempt in range(3):
            try:
                with urllib.request.urlopen(base+name,timeout=55)as response:
                    check(response.url.startswith("https://repo.msys2.org/"),"Unexpected package endpoint")
                    data=response.read(size+1)
                check(len(data)<=size and hashlib.sha256(data).hexdigest()==digest,"Unrecognized package "+name)
                with path.open("xb")as f:f.write(data)
                return path
            except OSError:
                if attempt==2:raise
                time.sleep(attempt+1)
    def download(p):
        name=p["filename"]
        check(re.fullmatch(r"mingw-w64-ucrt-x86_64-[A-Za-z0-9._+~-]+-any\.pkg\.tar\.zst",name)
              and 0<p["bytes"]<64000000, "Unexpected package name or size")
        file=get(name,p["bytes"],p["sha256"])
        signature=get(name+".sig",8192,p["sig_sha256"])
        v=subprocess.run([*opts,"--status-fd","1","--verify",signature.name,file.name],
                         cwd=scratch,env=clean,capture_output=True,timeout=50)
        check(v.returncode==0 and b"[GNUPG:] VALIDSIG " in v.stdout and
              not any(b"[GNUPG:] "+bad in v.stdout for bad in [b"BADSIG",b"REVKEYSIG",b"EXPKEYSIG",b"EXPSIG",b"ERRSIG"]),
              "Signature verification failed for "+name+" "+v.stderr.decode(errors="replace")[-230:])
        return file
    with ThreadPoolExecutor(4)as pool:
        packages=list(pool.map(download,pins["packages"]))
    print("NT SIGNED "+json.dumps(dict(count=len(packages),keyring=sha(key))),flush=True)
    archives=[x for x in tools if x.is_file()]
    for file in packages:
        for tar in archives:
            ls=subprocess.run([tar,"-tf",file.name],cwd=scratch,env=clean,capture_output=True,timeout=75)
            if not ls.returncode:break
        check(ls.returncode==0,"No supported archive reader")
        names=[n for n in ls.stdout.decode().splitlines()if re.fullmatch(r"ucrt64/bin/[A-Za-z0-9_+.-]+\.dll",n,re.I)]
        if not names:continue
        listing=subprocess.run([tar,"-xf",file.name,*names],env=clean,cwd=scratch,capture_output=True,timeout=90)
        check(listing.returncode==0,"Library extraction failed")
        for name in names:
            source=scratch/name
            dest=libraries/source.name
            check(source.resolve(strict=True)==source and source.is_file() and not dest.exists(),"Library alias")
            shutil.copyfile(source,dest)
    result={f.name:sha(f) for f in sorted(libraries.iterdir())}
    check("opengl32.dll" in result and "libgallium_wgl.dll" in result,"Missing Mesa OpenGL provider")
    print("NT RENDERER "+json.dumps(dict(libraries=len(result),provider=result["opengl32.dll"],
          engine=result["libgallium_wgl.dll"],manifest=hashlib.sha256(json.dumps(result,sort_keys=True).encode()).hexdigest())),flush=True)
    return libraries


if __name__=="__main__":
    provision(Path(sys.argv[1]))
