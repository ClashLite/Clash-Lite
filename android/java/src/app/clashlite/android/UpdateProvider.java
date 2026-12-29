package app.clashlite.android;

import android.content.ClipData;
import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.pm.Signature;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Build;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.util.Arrays;
import java.util.zip.ZipFile;

/** Read-only handoff of a single app-private update to Android's install UI. */
public final class UpdateProvider extends ContentProvider {
    private static final String APK = "application/vnd.android.package-archive";

    private static File resolve(Context context, String name) throws IOException {
        if (name == null || !name.matches("ClashLite-[A-Za-z0-9.+_-]+-android-(arm64-v8a|armeabi-v7a|x86_64)\\.apk")) {
            throw new FileNotFoundException();
        }
        File file = new File(new File(context.getFilesDir(), "updates"), name);
        if (!file.isFile() || !file.getCanonicalFile().equals(file.getAbsoluteFile())) {
            throw new FileNotFoundException();
        }
        return file;
    }

    @SuppressWarnings("deprecation")
    private static long versionCode(PackageInfo info) {
        return Build.VERSION.SDK_INT >= 28 ? info.getLongVersionCode() : info.versionCode;
    }

    @SuppressWarnings("deprecation")
    private static Signature[] signers(PackageInfo info) {
        if (Build.VERSION.SDK_INT < 28) return info.signatures;
        return info.signingInfo == null ? null : info.signingInfo.getApkContentsSigners();
    }

    /** Android checks the signer again when committing the installation. */
    @SuppressWarnings("deprecation")
    static boolean check(Context context, String name, String version, boolean open) {
        try {
            File file = resolve(context, name);
            // Reject a mislabelled APK even when its manifest and signature are valid.
            try (ZipFile archive = new ZipFile(file)) {
                if (!UpdateArchive.supports(archive, name, version, Build.SUPPORTED_ABIS)) return false;
            }
            PackageManager manager = context.getPackageManager();
            String id = context.getPackageName();
            int flags = Build.VERSION.SDK_INT >= 28 ? PackageManager.GET_SIGNING_CERTIFICATES : PackageManager.GET_SIGNATURES;
            PackageInfo installed = manager.getPackageInfo(id, flags);
            PackageInfo next = manager.getPackageArchiveInfo(file.getPath(), flags);
            if (next == null || !id.equals(next.packageName) || !version.equals(next.versionName)
                    || versionCode(next) <= versionCode(installed)
                    || next.applicationInfo == null || next.applicationInfo.minSdkVersion > Build.VERSION.SDK_INT) return false;
            Signature[] existing = signers(installed);
            Signature[] candidate = signers(next);
            if (existing == null || existing.length != 1 || existing[0] == null
                    || !Arrays.equals(existing, candidate)) return false;
            if (open) context.startActivity(installerIntent(id, name));
            return true;
        } catch (IOException | PackageManager.NameNotFoundException | RuntimeException invalid) {
            return false;
        }
    }

    // Verify on the I/O dispatcher. Only a still-active foreground Activity may
    // start this intent, after the user confirms the exact offered version.
    static Intent prepareInstall(Context context, String name, String version) {
        return check(context, name, version, false)
                ? installerIntent(context.getPackageName(), name) : null;
    }

    private static Intent installerIntent(String id, String name) {
        Uri uri = new Uri.Builder().scheme("content").authority(id + ".updates")
                .appendPath(name).build();
        Intent intent = new Intent(Intent.ACTION_VIEW).setDataAndType(uri, APK)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_GRANT_READ_URI_PERMISSION);
        intent.setClipData(ClipData.newRawUri("APK", uri));
        return intent;
    }

    private File file(Uri uri) throws FileNotFoundException {
        Context context = getContext();
        if (context == null || !(context.getPackageName() + ".updates").equals(uri.getAuthority())
                || uri.getPathSegments().size() != 1) throw new FileNotFoundException();
        try {
            return resolve(context, uri.getLastPathSegment());
        } catch (IOException invalid) {
            throw new FileNotFoundException();
        }
    }

    @Override public boolean onCreate() { return true; }
    @Override public String getType(Uri uri) { return APK; }
    @Override public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!"r".equals(mode)) throw new FileNotFoundException();
        return ParcelFileDescriptor.open(file(uri), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override public Cursor query(Uri uri, String[] projection, String selection,
                                  String[] selectionArgs, String sortOrder) {
        try {
            File apk = file(uri);
            String[] cols = projection == null
                    ? new String[]{OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE} : projection;
            MatrixCursor result = new MatrixCursor(cols, 1);
            MatrixCursor.RowBuilder row = result.newRow();
            for (String col : cols) {
                if (OpenableColumns.DISPLAY_NAME.equals(col)) row.add(apk.getName());
                else if (OpenableColumns.SIZE.equals(col)) row.add(apk.length());
                else row.add(null);
            }
            return result;
        } catch (FileNotFoundException missing) {
            return null;
        }
    }

    @Override public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException(); }
    @Override public int update(Uri uri, ContentValues values, String where, String[] args) { throw new UnsupportedOperationException(); }
    @Override public int delete(Uri uri, String where, String[] args) { throw new UnsupportedOperationException(); }
}
