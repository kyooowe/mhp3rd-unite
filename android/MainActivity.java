package org.mhp3rd.unite;

import android.app.NativeActivity;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Handler;
import android.provider.DocumentsContract;
import android.provider.DocumentsContract.Document;
import android.widget.Toast;
import java.io.*;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;

public final class MainActivity extends NativeActivity {
    static { System.loadLibrary("unite"); }
    private static native void setPaused(boolean paused);
    private static native int nextRequest();
    private static native void finishRequest(int result);
    private static final int DISC = 1, ELF = 2, IMPORT = 3, EXPORT = 4;
    private final Handler handler = new Handler();
    private static native int displayPolicy(int refresh, int maxRefresh, int thermal, int tier);
    private android.view.Surface gameSurface;
    private int requestedHz = -1;
    private int tier;
    private long nextDisplayPoll;

    @Override protected void onCreate(android.os.Bundle state) {
        android.app.ActivityManager manager = getSystemService(android.app.ActivityManager.class);
        android.app.ActivityManager.MemoryInfo info = new android.app.ActivityManager.MemoryInfo();
        manager.getMemoryInfo(info);
        String chip = (android.os.Build.VERSION.SDK_INT >= 31 ? android.os.Build.SOC_MODEL
                : android.os.Build.HARDWARE).toUpperCase(java.util.Locale.ROOT);
        tier = manager.isLowRamDevice() || info.totalMem < (4L << 30)
                || chip.matches(".*(SM4[0-9]{3}|SM6[0-9]{3}|SDM6[0-9]{2}).*") ? 1
                : chip.matches(".*(SM8[0-9]{3}).*") && info.totalMem >= (6L << 30) ? 3 : 2;
        updateDisplay();
        super.onCreate(state);
    }

    @Override public void surfaceCreated(android.view.SurfaceHolder holder) {
        super.surfaceCreated(holder);
        gameSurface = holder.getSurface();
        requestedHz = -1;
    }

    @Override public void surfaceDestroyed(android.view.SurfaceHolder holder) {
        gameSurface = null;
        super.surfaceDestroyed(holder);
    }

    private void updateDisplay() {
        long now = android.os.SystemClock.uptimeMillis();
        if (now < nextDisplayPoll && requestedHz >= 0) return;
        nextDisplayPoll = now + 750;
        android.view.Display display = getWindowManager().getDefaultDisplay();
        int hz = Math.round(display.getRefreshRate());
        int max = hz;
        android.view.Display.Mode current = display.getMode();
        for (android.view.Display.Mode mode : display.getSupportedModes()) {
            if (mode.getPhysicalWidth() == current.getPhysicalWidth()
                    && mode.getPhysicalHeight() == current.getPhysicalHeight())
                max = Math.max(max, Math.round(mode.getRefreshRate()));
        }
        int thermal = android.os.Build.VERSION.SDK_INT >= 29
                ? getSystemService(android.os.PowerManager.class).getCurrentThermalStatus() : 0;
        int target = displayPolicy(hz, max, thermal, tier);
        if (target == requestedHz || gameSurface == null || !gameSurface.isValid()) return;
        try {
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                gameSurface.setFrameRate(target, android.view.Surface.FRAME_RATE_COMPATIBILITY_DEFAULT);
            } else {
                android.view.WindowManager.LayoutParams params = getWindow().getAttributes();
                params.preferredRefreshRate = target;
                getWindow().setAttributes(params);
            }
            requestedHz = target;
        } catch (IllegalArgumentException | IllegalStateException ignored) {
            // The surface may have been replaced during resume.
        }
    }

    private final Runnable picker = new Runnable() {
        public void run() {
            updateDisplay();
            int op = nextRequest();
            if (op > 0) {
                Intent intent = new Intent(op <= ELF ? Intent.ACTION_OPEN_DOCUMENT : Intent.ACTION_OPEN_DOCUMENT_TREE);
                if (op <= ELF) intent.addCategory(Intent.CATEGORY_OPENABLE).setType("*/*");
                try { startActivityForResult(intent, op); }
                catch (RuntimeException e) { finishRequest(-2); }
            }
            handler.postDelayed(this, 180);
        }
    };

    @Override protected void onResume() {
        super.onResume();
        setPaused(false);
        handler.post(picker);
    }

    @Override protected void onPause() {
        setPaused(true);
        handler.removeCallbacks(picker);
        super.onPause();
    }

    @Override protected void onActivityResult(int op, int status, Intent data) {
        super.onActivityResult(op, status, data);
        if (status != RESULT_OK || data == null || data.getData() == null) {
            finishRequest(-1);
            return;
        }
        Uri uri = data.getData();
        new Thread(() -> {
            try {
                if (op == DISC || op == ELF) {
                    File dest = new File(getFilesDir(), op == DISC ? "incoming.iso" : "inspect.elf");
                    try (InputStream in = getContentResolver().openInputStream(uri)) {
                        Files.copy(in, dest.toPath(), StandardCopyOption.REPLACE_EXISTING);
                    } catch (Exception e) {
                        dest.delete();
                        throw e;
                    }
                } else {
                    Uri folder = DocumentsContract.buildDocumentUriUsingTree(uri, DocumentsContract.getTreeDocumentId(uri));
                    if (op == IMPORT) importSave(folder);
                    if (op == EXPORT) exportSave(folder);
                }
                finishRequest(op);
            } catch (Exception e) {
                runOnUiThread(() -> Toast.makeText(this, e.getMessage(), Toast.LENGTH_LONG).show());
                finishRequest(-2);
            }
        }, "Unite storage").start();
    }

    private static String name(String s) throws IOException {
        if (s == null || s.isEmpty() || s.equals(".") || s.equals("..") || s.contains("/") || s.contains("\\"))
            throw new IOException("Invalid save name");
        return s;
    }

    private void importSave(Uri folder) throws IOException {
        File root = new File(getFilesDir(), "savedata");
        root.mkdirs();
        File dest;
        try (Cursor c = getContentResolver().query(folder, new String[]{Document.COLUMN_DISPLAY_NAME}, null, null, null)) {
            if (c == null || !c.moveToFirst()) throw new IOException("Cannot read folder");
            dest = new File(root, name(c.getString(0)));
        }
        if (dest.exists()) throw new IOException("That save slot already exists");
        File temp = Files.createTempDirectory(getCacheDir().toPath(), "slot").toFile();
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(folder, DocumentsContract.getDocumentId(folder));
        String[] fields = {Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE};
        try (Cursor c = getContentResolver().query(children, fields, null, null, null)) {
            if (c == null) throw new IOException("Cannot list save");
            while (c.moveToNext()) {
                if (Document.MIME_TYPE_DIR.equals(c.getString(2))) throw new IOException("Select one PSP save slot");
                Uri file = DocumentsContract.buildDocumentUriUsingTree(folder, c.getString(0));
                try (InputStream in = getContentResolver().openInputStream(file)) {
                    Files.copy(in, new File(temp, name(c.getString(1))).toPath());
                }
            }
            if (!new File(temp, "PARAM.SFO").isFile() && !new File(temp, "MHP3RD.BIN.runtime").isFile())
                throw new IOException("Select a PSP or Unite save slot");
            Files.move(temp.toPath(), dest.toPath());
        } finally {
            File[] files = temp.listFiles();
            if (files != null) for (File f : files) f.delete();
            temp.delete();
        }
    }

    private void exportSave(Uri folder) throws IOException {
        String slot = name(new String(Files.readAllBytes(new File(getFilesDir(), "export-slot").toPath()), "UTF-8"));
        File[] files = new File(new File(getFilesDir(), "savedata"), slot).listFiles();
        if (files == null) throw new IOException("Cannot read save");
        Uri out = DocumentsContract.createDocument(getContentResolver(), folder, Document.MIME_TYPE_DIR, slot);
        if (out == null) throw new IOException("Cannot create save folder");
        for (File file : files) {
            if (!file.isFile()) throw new IOException("Expected a flat PSP save slot");
            Uri target = DocumentsContract.createDocument(getContentResolver(), out, "application/octet-stream", file.getName());
            try (OutputStream stream = getContentResolver().openOutputStream(target)) {
                Files.copy(file.toPath(), stream);
            }
        }
    }
}
