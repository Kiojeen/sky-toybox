package io.github.kiojeen.skytoybox;

import android.content.ContentResolver;
import android.database.Cursor;
import android.net.Uri;
import android.provider.DocumentsContract;
import android.provider.DocumentsContract.Document;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileOutputStream;
import java.io.FilterInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InterruptedIOException;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;

/** Copies the game's files out of a folder or a zip file that the user chose. */
final class Fetch {
    interface Step {
        void at(long done, long all);
    }

    private static final class Doc {
        Uri uri;
        String path;
        long size;
    }

    volatile boolean stop;
    private final ContentResolver files;
    private final Uri from;
    private final File to;
    private final Step step;
    private long done, all, told;

    Fetch(ContentResolver files, Uri from, File to, Step step) {
        this.files = files;
        this.from = from;
        this.to = to;
        this.step = step;
    }

    /**
     * Programs and logs of the PC version are of no use here. The sound library is: the tables
     * that most of the recordings are packed with are in it.
     */
    private static boolean wanted(String path) {
        String p = path.toLowerCase(Locale.ROOT);
        String name = p.substring(p.lastIndexOf('/') + 1);
        if (name.startsWith("fmod") && name.endsWith(".dll") && !name.contains("studio")) {
            return true;
        }
        for (String end : new String[] {".exe", ".dll", ".lib", ".res", ".log", ".pdb", ".spv"}) {
            if (p.endsWith(end)) {
                return false;
            }
        }
        return !p.contains("crash_reports/") && !p.startsWith("__macosx/");
    }

    private void more(long n) throws IOException {
        if (stop) {
            throw new InterruptedIOException("stopped");
        }
        done += n;
        long now = System.currentTimeMillis();
        if (now - told > 100) {
            told = now;
            step.at(done, all);
        }
    }

    static void copy(InputStream in, File to, Fetch f) throws IOException {
        if (in == null) {
            throw new IOException("The file cannot be read");
        }
        // Under another name until it is whole, so that a broken-off copy is not taken for the file.
        File part = new File(to.getPath() + ".part");
        byte[] some = new byte[1 << 18];
        try (InputStream i = in; FileOutputStream o = new FileOutputStream(part)) {
            for (int n; (n = i.read(some)) > 0; ) {
                o.write(some, 0, n);
                if (f != null) {
                    f.more(n);
                }
            }
        }
        if (!part.renameTo(to)) {
            throw new IOException("The file cannot be written: " + to.getName());
        }
    }

    /** Where a file goes; never outside the folder, whatever its name says. */
    private File place(String path) throws IOException {
        File f = new File(to, path);
        if (!f.getCanonicalPath().startsWith(to.getCanonicalPath() + File.separator)) {
            throw new IOException("A file in there has a path that leads out of it");
        }
        f.getParentFile().mkdirs();
        return f;
    }

    void folder() throws IOException {
        List<Doc> docs = new ArrayList<>();
        list(DocumentsContract.getTreeDocumentId(from), "", docs);
        for (Doc d : docs) {
            all += d.size;
        }
        room(all);
        for (Doc d : docs) {
            File f = place(d.path);
            if (f.isFile() && f.length() == d.size) {
                more(d.size);
            } else {
                copy(files.openInputStream(d.uri), f, this);
            }
        }
    }

    private void room(long need) throws IOException {
        to.mkdirs();
        if (to.getUsableSpace() < need) {
            throw new IOException(String.format(Locale.ROOT, "There is not enough room: the game takes %.1f GB and %.1f GB are free", need / 1e9, to.getUsableSpace() / 1e9));
        }
    }

    private void list(String id, String path, List<Doc> out) throws IOException {
        more(0);
        List<String[]> inside = new ArrayList<>();
        String[] what = {Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE, Document.COLUMN_SIZE};
        try (Cursor c = files.query(DocumentsContract.buildChildDocumentsUriUsingTree(from, id), what, null, null, null)) {
            while (c != null && c.moveToNext()) {
                String at = path + c.getString(1);
                if (Document.MIME_TYPE_DIR.equals(c.getString(2))) {
                    inside.add(new String[] {c.getString(0), at + "/"});
                } else if (wanted(at)) {
                    Doc d = new Doc();
                    d.uri = DocumentsContract.buildDocumentUriUsingTree(from, c.getString(0));
                    d.path = at;
                    d.size = c.getLong(3);
                    out.add(d);
                }
            }
        }
        for (String[] f : inside) {
            list(f[0], f[1], out);
        }
    }

    void zip() throws IOException {
        try (Cursor c = files.query(from, new String[] {OpenableColumns.SIZE}, null, null, null)) {
            all = c != null && c.moveToFirst() ? c.getLong(0) : 0;
        }
        room(all);
        InputStream raw = files.openInputStream(from);
        if (raw == null) {
            throw new IOException("The file cannot be read");
        }
        // Progress is told in bytes of the zip file, whose length is known.
        InputStream counted = new FilterInputStream(raw) {
            @Override
            public int read() throws IOException {
                int b = super.read();
                more(b < 0 ? 0 : 1);
                return b;
            }

            @Override
            public int read(byte[] b, int at, int n) throws IOException {
                int got = super.read(b, at, n);
                more(Math.max(got, 0));
                return got;
            }
        };
        try (ZipInputStream z = new ZipInputStream(new java.io.BufferedInputStream(counted, 1 << 18))) {
            for (ZipEntry e; (e = z.getNextEntry()) != null; ) {
                String path = e.getName().replace('\\', '/');
                if (e.isDirectory() || !wanted(path)) {
                    continue;
                }
                // The entry's end is the stream's end here, and closing it must not close the zip.
                copy(new FilterInputStream(z) {
                    @Override
                    public void close() {}
                }, place(path), null);
            }
        }
    }
}
