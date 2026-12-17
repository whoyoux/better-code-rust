package local.pnl12a.android;

import android.app.Activity;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.os.Bundle;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowManager;

public final class Probe extends Activity {
    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        getWindow().setDecorFitsSystemWindows(false);
        setContentView(new View(this) {
            private final Paint paint = new Paint();
            private int frame;
            private boolean white;

            @Override public boolean onTouchEvent(MotionEvent event) {
                if (event.getActionMasked() == MotionEvent.ACTION_DOWN) white = !white;
                return true;
            }

            @Override protected void onDraw(Canvas canvas) {
                int w = getWidth(), h = getHeight();
                canvas.drawColor(white ? Color.WHITE : Color.BLACK);
                // Eight bars encode the draw counter. Reserve one constant bar at each end.
                for (int i = 0; i < 10; ++i) {
                    boolean on = i == 0 || (i < 9 && (frame & (1 << (i - 1))) != 0);
                    paint.setColor(on ? Color.WHITE : Color.BLACK);
                    canvas.drawRect(w*i/10, h/5, w*(i+1)/10, h*3/10, paint);
                }
                int left = (frame % 120) * (w - w/12) / 119;
                paint.setColor(Color.GREEN);
                canvas.drawRect(left, 2*h/3, left + w/12, 4*h/5, paint);
                frame++;
                postInvalidateOnAnimation();
            }
        });
    }

    @Override public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused) getWindow().getInsetsController().hide(WindowInsets.Type.systemBars());
    }
}
