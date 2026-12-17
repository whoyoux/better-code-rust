"""Build the offline fixture with a disposable signing key. Does not install or launch it."""
import os
from pathlib import Path
import secrets
import subprocess
import tempfile

sdk = Path(os.environ["ANDROID_HOME"])
jar = sdk / "platforms/android-35/android.jar"
tools = sdk / "build-tools/35.0.0"
out = Path("target/probe.apk").resolve()
out.parent.mkdir(exist_ok=True)
windows = os.name == "nt"


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


with tempfile.TemporaryDirectory() as work:
    tmp = Path(work)
    run("javac", "-source", "8", "-target", "8", "-Xlint:-options", "-bootclasspath", jar,
        "-d", tmp, "Probe.java")
    run("java", "-cp", tools / "lib/d8.jar", "com.android.tools.r8.D8", "--min-api", "30",
        "--lib", jar, "--output", tmp, *tmp.rglob("*.class"))
    aapt = tools / ("aapt.exe" if windows else "aapt")
    run(aapt, "package", "-M", "AndroidManifest.xml", "-I", jar, "-F", tmp / "probe.apk")
    run(aapt, "add", "probe.apk", "classes.dex", cwd=tmp)
    password = secrets.token_hex(24)
    run("keytool", "-genkeypair", "-keystore", "probe.p12", "-alias", "probe", "-keyalg",
        "RSA", "-dname", "CN=Probe", "-validity", "1", "-storepass:env", "PROBE_PASSWORD",
        cwd=tmp, env=dict(os.environ, PROBE_PASSWORD=password))
    run("java", "-jar", tools / "lib/apksigner.jar", "sign", "--ks", "probe.p12",
        "--ks-pass", "stdin", "--out", out, "probe.apk", input=(password + "\n").encode(), cwd=tmp)
