package io.github.kiojeen.skytoybox;

import android.app.NativeActivity;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.database.Cursor;
import android.graphics.Insets;
import android.media.MediaScannerConnection;
import android.net.Uri;
import android.os.Bundle;
import android.os.Environment;
import android.os.Process;
import android.provider.OpenableColumns;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.webkit.MimeTypeMap;
import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * The window of the app. Everything in it is drawn by the native side (crates/phone); what is here
 * is what only Java may ask of the system: file pickers, the keyboard, sharing, the edges.
 */
public final class ToyActivity extends NativeActivity {
    static {
        System.loadLibrary("skytoybox");
    }

    static native void ready(String inside, String own, String shared);
    static native void edges(int left, int top, int right, int bottom, int keyboard);
    /** what: 0 text, 1 a word being put together, 2 n characters to take away, 3 enter, 4 back. */
    static native void typed(int what, int n, String text);
    static native void paused();
    static native void picked(int id, String[] files);
    static native void fetching(int id, long done, long all);
    /** error is empty if all is well. */
    static native void fetched(int id, String error, boolean chosen);

    /** The native side can start once in a process. */
    private static boolean started;
    private static volatile ToyActivity here;
    private static volatile Fetch fetch;

    private static final class Question {
        boolean files, zip;
        String to;
    }

    private static final Map<Integer, Question> asked = new HashMap<>();
    private Keys keys;

    @Override
    protected void onCreate(Bundle state) {
        here = this;
        File own = getExternalFilesDir(null);
        ready(getFilesDir().getPath(), (own == null ? getFilesDir() : own).getPath(), Environment.getExternalStorageDirectory().getPath());
        super.onCreate(state);
        if (started) {
            startActivity(new Intent(this, Again.class).putExtra("pid", Process.myPid()));
            return;
        }
        started = true;
        getWindow().setDecorFitsSystemWindows(false);
        getWindow().getAttributes().layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
        keys = new Keys(this);
        addContentView(keys, new ViewGroup.LayoutParams(1, 1));
        getWindow().getDecorView().setOnApplyWindowInsetsListener((v, in) -> {
            Insets bars = in.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            edges(bars.left, bars.top, bars.right, bars.bottom, in.getInsets(WindowInsets.Type.ime()).bottom);
            return in;
        });
    }

    @Override
    protected void onPause() {
        paused();
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        if (here == this) {
            // Everything was saved when the window was left. The native side does not end by
            // itself, and the next start needs a process of its own.
            Process.killProcess(Process.myPid());
        }
        super.onDestroy();
    }

    @Override
    public void onBackPressed() {
        typed(4, 0, "");
    }

    static void stepBack() {
        run(a -> a.moveTaskToBack(true));
    }

    private interface Act {
        void on(ToyActivity a);
    }

    private static void run(Act act) {
        ToyActivity a = here;
        if (a != null) {
            a.runOnUiThread(() -> act.on(a));
        }
    }

    static void stayAwake(boolean on) {
        run(a -> {
            int flag = android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON;
            if (on) a.getWindow().addFlags(flag);
            else a.getWindow().clearFlags(flag);
        });
    }

    // The keyboard.

    static void keyboard(boolean show) {
        run(a -> {
            InputMethodManager m = a.getSystemService(InputMethodManager.class);
            if (show) {
                a.keys.requestFocus();
                m.showSoftInput(a.keys, 0);
            } else {
                m.hideSoftInputFromWindow(a.keys.getWindowToken(), 0);
                a.keys.clearFocus();
            }
        });
    }

    /** An invisible field that the keyboard types into; the text itself lives in the native side. */
    private static final class Keys extends View {
        Keys(ToyActivity a) {
            super(a);
            setFocusable(true);
            setFocusableInTouchMode(true);
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return true;
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo info) {
            info.inputType = EditorInfo.TYPE_CLASS_TEXT | EditorInfo.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
            info.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN | EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_ACTION_DONE;
            return new BaseInputConnection(this, false) {
                private String draft = "";

                @Override
                public boolean commitText(CharSequence text, int at) {
                    draft = "";
                    if (text.toString().equals("\n")) {
                        typed(3, 0, "");
                    } else {
                        typed(0, 0, text.toString());
                    }
                    return true;
                }

                @Override
                public boolean setComposingText(CharSequence text, int at) {
                    draft = text.toString();
                    typed(1, 0, draft);
                    return true;
                }

                @Override
                public boolean finishComposingText() {
                    if (!draft.isEmpty()) {
                        typed(0, 0, draft);
                        draft = "";
                    }
                    return true;
                }

                @Override
                public boolean deleteSurroundingText(int before, int after) {
                    typed(2, before, "");
                    return true;
                }

                @Override
                public boolean performEditorAction(int action) {
                    typed(3, 0, "");
                    return true;
                }

                @Override
                public boolean sendKeyEvent(KeyEvent e) {
                    if (e.getAction() != KeyEvent.ACTION_DOWN) {
                        return true;
                    }
                    if (e.getKeyCode() == KeyEvent.KEYCODE_DEL) {
                        typed(2, 1, "");
                    } else if (e.getKeyCode() == KeyEvent.KEYCODE_ENTER) {
                        typed(3, 0, "");
                    } else if (e.getUnicodeChar() != 0) {
                        typed(0, 0, new String(Character.toChars(e.getUnicodeChar())));
                    }
                    return true;
                }
            };
        }
    }

    // Files.

    static void pickFiles(int id, boolean many) {
        Question q = new Question();
        q.files = true;
        // Few of the app's files have a type of their own, so the picker shows all of them.
        Intent ask = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*");
        ask.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, many);
        ask(id, q, ask);
    }

    static void fetchFolder(int id, boolean zip, String to) {
        Question q = new Question();
        q.zip = zip;
        q.to = to;
        Intent ask = zip
            ? new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("application/zip")
            : new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
        ask(id, q, ask);
    }

    /**
     * The installed game, if there is one: its version, then the paths of its packages. Any app may
     * read those; the game's own data is out of reach and is not asked for.
     */
    static String[] installedSky() {
        ToyActivity a = here;
        List<String> out = new ArrayList<>();
        if (a == null) {
            return new String[0];
        }
        PackageManager all = a.getPackageManager();
        Intent home = new Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER);
        for (ResolveInfo r : all.queryIntentActivities(home, 0)) {
            ApplicationInfo app = r.activityInfo.applicationInfo;
            // From thatgamecompany, and from NetEase in China.
            if (!app.packageName.startsWith("com.tgc.sky") && !app.packageName.startsWith("com.netease.sky")) {
                continue;
            }
            try {
                PackageInfo is = all.getPackageInfo(app.packageName, 0);
                out.add(app.packageName + " " + is.versionName + " " + is.getLongVersionCode());
            } catch (PackageManager.NameNotFoundException e) {
                continue;
            }
            out.add(app.sourceDir);
            if (app.splitSourceDirs != null) {
                out.addAll(Arrays.asList(app.splitSourceDirs));
            }
            break;
        }
        return out.toArray(new String[0]);
    }

    /** Free bytes where this folder is or will be. */
    static long room(String path) {
        File f = new File(path);
        while (f != null && !f.exists()) {
            f = f.getParentFile();
        }
        return f == null ? 0 : f.getUsableSpace();
    }

    static void stopFetching() {
        Fetch f = fetch;
        if (f != null) {
            f.stop = true;
        }
    }

    private static void ask(int id, Question q, Intent intent) {
        run(a -> {
            asked.put(id, q);
            try {
                a.startActivityForResult(intent, id);
            } catch (ActivityNotFoundException e) {
                asked.remove(id);
                picked(id, new String[0]);
            }
        });
    }

    @Override
    protected void onActivityResult(int id, int result, Intent data) {
        super.onActivityResult(id, result, data);
        Question q = asked.remove(id);
        if (q == null) {
            return;
        }
        if (result != RESULT_OK || data == null) {
            picked(id, new String[0]);
            return;
        }
        if (q.files) {
            List<Uri> all = new ArrayList<>();
            ClipData many = data.getClipData();
            for (int i = 0; many != null && i < many.getItemCount(); i++) {
                all.add(many.getItemAt(i).getUri());
            }
            if (many == null && data.getData() != null) {
                all.add(data.getData());
            }
            new Thread(() -> picked(id, borrow(all))).start();
        } else {
            Fetch f = new Fetch(getContentResolver(), data.getData(), new File(q.to), (done, sum) -> fetching(id, done, sum));
            fetch = f;
            new Thread(() -> {
                String error = "";
                try {
                    if (q.zip) {
                        f.zip();
                    } else {
                        f.folder();
                    }
                } catch (Exception e) {
                    error = f.stop ? "" : e.getMessage() == null ? e.toString() : e.getMessage();
                }
                fetch = null;
                fetched(id, error, true);
            }).start();
        }
    }

    /** Copies chosen files to the cache, where they are ordinary files with their names. */
    private String[] borrow(List<Uri> all) {
        List<String> out = new ArrayList<>();
        // Each in a folder of its own, so that two of one name stay apart.
        File room = new File(getCacheDir(), "picked/" + System.currentTimeMillis());
        for (Uri uri : all) {
            File to = new File(new File(room, String.valueOf(out.size())), name(uri));
            try {
                to.getParentFile().mkdirs();
                Fetch.copy(getContentResolver().openInputStream(uri), to, null);
                out.add(to.getPath());
            } catch (IOException e) {
                e.printStackTrace();
            }
        }
        return out.toArray(new String[0]);
    }

    private String name(Uri uri) {
        try (Cursor c = getContentResolver().query(uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst() && c.getString(0) != null) {
                // Only the last part: a name is chosen by whoever lends the file.
                String n = new File(c.getString(0)).getName();
                return n.isEmpty() || n.equals("..") || n.equals(".") ? "file" : n;
            }
        }
        return "file";
    }

    // Other apps.

    private static String type(String path) {
        String t = MimeTypeMap.getSingleton().getMimeTypeFromExtension(path.substring(path.lastIndexOf('.') + 1).toLowerCase());
        return t == null ? "application/octet-stream" : t;
    }

    static void announce(String path) {
        run(a -> MediaScannerConnection.scanFile(a, new String[] {path}, null, null));
    }

    static void share(String path) {
        run(a -> MediaScannerConnection.scanFile(a, new String[] {path}, null, (p, uri) -> run(b -> {
            if (uri == null) {
                return;
            }
            Intent send = new Intent(Intent.ACTION_SEND).setType(type(path)).putExtra(Intent.EXTRA_STREAM, uri);
            send.setClipData(ClipData.newRawUri(null, uri));
            b.startActivity(Intent.createChooser(send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION), null));
        })));
    }

    static void copyText(String text) {
        run(a -> a.getSystemService(ClipboardManager.class).setPrimaryClip(ClipData.newPlainText("Sky Toybox", text)));
    }

    static void browse(String address) {
        run(a -> {
            try {
                a.startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(address)));
            } catch (ActivityNotFoundException e) {
                e.printStackTrace();
            }
        });
    }
}
