package dev.nexdroid.probe;

import android.app.Activity;
import android.content.SharedPreferences;
import android.os.Bundle;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.TextView;
import java.net.InetSocketAddress;
import java.net.Socket;

/** Exercises what NEXDROID's end-to-end tests need to observe. */
public class MainActivity extends Activity {
    private TextView status;
    private int maxPointers;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setPadding(24, 24, 24, 24);

        final SharedPreferences prefs = getSharedPreferences("probe", MODE_PRIVATE);
        final TextView count = text(root, "Count: " + prefs.getInt("count", 0));
        button(root, "Add one", new View.OnClickListener() {
            public void onClick(View v) {
                int n = prefs.getInt("count", 0) + 1;
                prefs.edit().putInt("count", n).commit();
                count.setText("Count: " + n);
            }
        });

        final EditText user = new EditText(this);
        user.setHint("User name");
        user.setSingleLine(true);
        root.addView(user);
        status = text(root, "Signed out");
        button(root, "Log in", new View.OnClickListener() {
            public void onClick(View v) {
                String u = user.getText().toString();
                status.setText(u.isEmpty() ? "Enter a user name" : "Welcome " + u);
            }
        });

        // Tries what a hostile app would: the computer's ADB server.
        final TextView net = text(root, "Host access: not tested");
        button(root, "Probe host", new View.OnClickListener() {
            public void onClick(View v) {
                new Thread(new Runnable() {
                    public void run() {
                        final String r = probe();
                        runOnUiThread(new Runnable() { public void run() { net.setText("Host access: " + r); } });
                    }
                }).start();
            }
        });

        button(root, "Crash", new View.OnClickListener() {
            public void onClick(View v) {
                throw new IllegalStateException("Deliberate probe crash");
            }
        });

        final TextView touch = text(root, "Pointers: 0");
        View pad = new View(this);
        pad.setBackgroundColor(0xFF12305C);
        pad.setContentDescription("Touch pad");
        pad.setOnTouchListener(new View.OnTouchListener() {
            public boolean onTouch(View v, MotionEvent e) {
                boolean up = e.getActionMasked() == MotionEvent.ACTION_UP || e.getActionMasked() == MotionEvent.ACTION_CANCEL;
                v.setBackgroundColor(up ? 0xFF12305C : 0xFF22D3EE); // lets a benchmark time touches
                maxPointers = Math.max(maxPointers, e.getPointerCount());
                touch.setText("Pointers: " + maxPointers + " at " + (int) e.getRawX() + "," + (int) e.getRawY());
                return true;
            }
        });
        root.addView(pad, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));
        setContentView(root);
    }

    private static String probe() {
        Socket s = new Socket();
        try {
            s.connect(new InetSocketAddress("10.0.2.2", 5037), 4000);
            return "REACHED";
        } catch (Exception e) {
            return "blocked";
        } finally {
            try { s.close(); } catch (Exception ignored) { }
        }
    }

    private TextView text(ViewGroup p, String s) {
        TextView t = new TextView(this);
        t.setText(s);
        p.addView(t);
        return t;
    }

    private void button(ViewGroup p, String s, View.OnClickListener l) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setText(s);
        b.setOnClickListener(l);
        p.addView(b);
    }
}
