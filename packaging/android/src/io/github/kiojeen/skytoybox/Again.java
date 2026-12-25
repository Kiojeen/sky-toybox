package io.github.kiojeen.skytoybox;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;
import android.os.Process;

/**
 * Ends the app's process and opens the app again. It runs in a process of its own. The system asks
 * for a second window in the same process after an update, for example.
 */
public final class Again extends Activity {
    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        Process.killProcess(getIntent().getIntExtra("pid", 0));
        startActivity(new Intent(this, ToyActivity.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK));
        finish();
        // Not kept for nothing.
        Runtime.getRuntime().exit(0);
    }
}
