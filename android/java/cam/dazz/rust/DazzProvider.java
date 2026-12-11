package cam.dazz.rust;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;

/** Read-only, grant-scoped access to this application's exported media. */
public final class DazzProvider extends ContentProvider {
    public boolean onCreate() { return true; }
    private File file(Uri uri) throws FileNotFoundException {
        try {
            File root = new File(getContext().getFilesDir(), "dazz-out").getCanonicalFile();
            File result = new File(root, uri.getLastPathSegment()).getCanonicalFile();
            if (!root.equals(result.getParentFile()) || !result.isFile()) throw new FileNotFoundException();
            return result;
        } catch (IOException | NullPointerException e) { throw new FileNotFoundException("Unknown media"); }
    }
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!"r".equals(mode)) throw new FileNotFoundException("Read-only media");
        return ParcelFileDescriptor.open(file(uri), ParcelFileDescriptor.MODE_READ_ONLY);
    }
    public String getType(Uri uri) { return uri.getLastPathSegment().endsWith(".mp4") ? "video/mp4" : "image/jpeg"; }
    public Cursor query(Uri uri, String[] columns, String selection, String[] args, String order) {
        try {
            File f = file(uri);
            String[] names = columns == null ? new String[]{OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE} : columns;
            MatrixCursor cursor = new MatrixCursor(names); Object[] row = new Object[names.length];
            for (int i=0; i<names.length; i++) row[i] = names[i].equals(OpenableColumns.SIZE) ? f.length() : f.getName();
            cursor.addRow(row); return cursor;
        } catch (FileNotFoundException e) { return null; }
    }
    public Uri insert(Uri uri, ContentValues values) { throw new UnsupportedOperationException(); }
    public int delete(Uri uri, String selection, String[] args) { throw new UnsupportedOperationException(); }
    public int update(Uri uri, ContentValues values, String selection, String[] args) { throw new UnsupportedOperationException(); }
}
