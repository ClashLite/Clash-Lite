"""Build independent routing test apps, without installing either app."""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile
import zipfile

HERE = Path(__file__).resolve().parent
MIN_API = 26
MANIFEST = """<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="app.clashlite.qa.{name}"{shared} android:versionCode="13" android:versionName="13">
    <uses-sdk android:minSdkVersion="{min_api}" android:targetSdkVersion="35" />
    <uses-permission android:name="android.permission.INTERNET" />
    <uses-permission android:name="android.permission.ACCESS_NETWORK_STATE" />
    <instrumentation android:name="qa.fixture.ProbeRunner" android:targetPackage="app.clashlite.qa.{name}" />
    <application android:label="ClashLite QA 测试" android:allowBackup="false">
        <provider android:name="qa.fixture.FixtureProvider"
            android:authorities="app.clashlite.qa.{name}.fixtures"
            android:exported="false" android:grantUriPermissions="true" />
        <activity android:name="qa.fixture.ShareProbe" android:exported="true" />
        <activity android:name="qa.fixture.RouteProbe" android:exported="true">
            <intent-filter>
                <action android:name="android.intent.action.MAIN"/>
                <category android:name="android.intent.category.LAUNCHER"/>
            </intent-filter>
        </activity>
    </application>
</manifest>"""


SEED = """<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="app.clashlite.qa.migration" android:versionCode="7" android:versionName="0.1.4">
    <uses-sdk android:minSdkVersion="{min_api}" android:targetSdkVersion="35" />
    <instrumentation android:name="qa.fixture.LegacySeed" android:targetPackage="app.clashlite.qa.migration" />
    <application android:label="ClashLite QA Migration" android:allowBackup="false" />
</manifest>"""


def build(*, shared_uid=False, migration=False):
    names = ("twinone", "twintwo") if shared_uid else ("alpha", "beta")
    shared = ' android:sharedUserId="app.clashlite.qa.twins"' if shared_uid else ""
    sources = ("RouteProbe.java", "ProbeRunner.java", "ShareProbe.java", "FixtureProvider.java")
    if migration:
        names = ("migration",)
        sources = ("LegacySeed.java",)
    sdk = Path(os.environ["ANDROID_HOME"])
    tools = sdk / "build-tools/35.0.0"
    jar = sdk / "platforms/android-35/android.jar"
    key = Path.home() / ".android/debug.keystore"
    if not key.is_file():
        raise SystemExit("Build a local debug APK first")
    out = HERE.parents[1] / ".local/route-probes"
    out.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        work = Path(tmp)

        def run(*args):
            subprocess.run(args, cwd=work, check=True)

        batch = ".bat" if os.name == "nt" else ""
        run("javac", "--release", "11", "-Xlint:all,-classfile", "-Werror", "-encoding", "UTF-8",
            "-classpath", jar, "-d", tmp, *(HERE / source for source in sources))
        run(tools / ("d8" + batch), "--lib", jar, "--min-api", str(MIN_API), "--output", tmp,
            *sorted((work / "qa/fixture").glob("*.class")))
        for name in names:
            xml = (SEED if migration else MANIFEST).format(name=name, min_api=MIN_API, shared=shared)
            (work / "AndroidManifest.xml").write_text(xml, encoding="utf8")
            apk = out / f"{name}.apk"
            run(tools / "aapt2", "link", "-I", jar, "--manifest", "AndroidManifest.xml", "-o", "raw.apk")
            with zipfile.ZipFile(work / "raw.apk", "a") as archive:
                archive.write(work / "classes.dex", "classes.dex")
                if migration:
                    for asset in ("legacy-profiles.json", "legacy-history.json"):
                        archive.write(HERE / "fixtures" / asset, "assets/" + asset)
                else:
                    archive.write(HERE / "select-a.qr", "assets/select-a.qr")
                    combined = (HERE / "combined.yaml.in").read_text(encoding="utf8").replace("@PORT@", "19280")
                    archive.writestr("assets/combined.yaml", combined.replace("\n", "\r\n").encode())
            run(tools / "zipalign", "-f", "4", "raw.apk", "aligned.apk")
            run(tools / ("apksigner" + batch), "sign", "--ks", key,
                "--ks-key-alias", "androiddebugkey", "--ks-pass", "pass:android",
                "--out", apk, "aligned.apk")
            run(tools / ("apksigner" + batch), "verify", apk)
            print(f"{name}: {apk.stat().st_size} bytes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--shared-uid", action="store_true", help="Build a separate matching-UID pair only")
    group.add_argument("--migration", action="store_true", help="Build the isolated versionCode 7 data seed")
    build(**vars(parser.parse_args()))
