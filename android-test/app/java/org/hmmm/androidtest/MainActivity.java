package org.hmmm.androidtest;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Typeface;
import android.os.Build;
import android.os.Bundle;
import android.util.Log;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

/** Runs the Rust test and shows its report, with a button to share it. */
public class MainActivity extends Activity {
    static {
        System.loadLibrary("hmmm_android_test");
    }

    private static native String runStep(int n);

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);

        TextView report = new TextView(this);
        report.setTypeface(Typeface.MONOSPACE);
        report.setTextSize(12);
        report.setTextIsSelectable(true);
        report.setText(Build.MANUFACTURER + " " + Build.MODEL
                + "\nAndroid " + Build.VERSION.RELEASE + ", " + Build.SUPPORTED_ABIS[0] + "\n");

        Button share = new Button(this);
        share.setText("Running, about a minute…");
        share.setEnabled(false);
        share.setOnClickListener(v -> startActivity(Intent.createChooser(
                new Intent(Intent.ACTION_SEND).setType("text/plain")
                        .putExtra(Intent.EXTRA_TEXT, report.getText().toString()), "Share results")));

        HorizontalScrollView wide = new HorizontalScrollView(this);
        wide.addView(report);
        ScrollView scroll = new ScrollView(this);
        scroll.addView(wide);
        LinearLayout page = new LinearLayout(this);
        page.setOrientation(LinearLayout.VERTICAL);
        page.setFitsSystemWindows(true);
        page.addView(share);
        page.addView(scroll);
        setContentView(page);

        new Thread(() -> {
            String part;
            for (int n = 0; (part = runStep(n)) != null; n++) {
                String text = part;
                for (String line : text.split("\n")) Log.i("HmmmTest", line);
                runOnUiThread(() -> report.append(text));
            }
            Log.i("HmmmTest", "DONE");
            runOnUiThread(() -> {
                share.setText("Share results");
                share.setEnabled(true);
            });
        }).start();
    }
}
