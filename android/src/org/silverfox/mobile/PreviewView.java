package org.silverfox.mobile;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;

public final class PreviewView extends View {
    private final Paint bitmapPaint = new Paint(Paint.FILTER_BITMAP_FLAG | Paint.ANTI_ALIAS_FLAG);
    private final Paint wellPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint borderPaint = new Paint(Paint.ANTI_ALIAS_FLAG);

    private final RectF dstRect = new RectF();
    private final RectF wellRect = new RectF();

    private Bitmap bitmap, before;
    private final PreviewGesture gesture;
    private final int doubleTapSlop;
    private long lastTap = -1;
    private float tapX, tapY;
    private final Runnable compare = this::startComparison;
    private ThemePalette palette = ThemePalette.SILVER;
    private final float density;

    public PreviewView(Context context) {
        super(context);
        ViewConfiguration config = ViewConfiguration.get(context);
        gesture = new PreviewGesture(config.getScaledTouchSlop());
        doubleTapSlop = config.getScaledDoubleTapSlop();
        this.density = context.getResources().getDisplayMetrics().density;

        borderPaint.setStyle(Paint.Style.STROKE);
        borderPaint.setStrokeWidth(Math.max(1f, density));

        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_YES);
    }

    public void setPalette(ThemePalette palette) {
        if (palette != null) {
            this.palette = palette;
            invalidate();
        }
    }

    public void setRenderedImage(Bitmap bitmap, Bitmap original, String contentDescription) {
        if (this.bitmap != bitmap || before != original) {
            endComparison();
            gesture.reset();
        }
        before = original;
        this.bitmap = bitmap;
        setContentDescription(contentDescription);
        invalidate();
    }

    private void startComparison() {
        if (before == null || bitmap == null) return;
        gesture.hold();
        invalidate();
    }

    private void capture(boolean capture) {
        if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(capture);
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        if (bitmap == null) return super.onTouchEvent(event);
        int action = event.getActionMasked();
        if (action == MotionEvent.ACTION_CANCEL) {
            endComparison();
            return true;
        }
        // Use the first two surviving pointers. Rebase on both entry and exit,
        // including when a third pointer replaces a lifted one.
        int skip = action == MotionEvent.ACTION_POINTER_UP ? event.getActionIndex() : -1;
        int i = skip == 0 ? 1 : 0;
        int j = i + 1;
        if (j == skip) j++;
        float x = event.getX(i) - getWidth() / 2f, y = event.getY(i) - getHeight() / 2f;
        float span = 0;
        if (j < event.getPointerCount()) {
            float dx = event.getX(j) - event.getX(i), dy = event.getY(j) - event.getY(i);
            x += dx / 2;
            y += dy / 2;
            span = (float) Math.hypot(dx, dy);
        }
        switch (action) {
            case MotionEvent.ACTION_DOWN:
                removeCallbacks(compare);
                if (lastTap >= 0 && event.getEventTime() - lastTap <= ViewConfiguration.getDoubleTapTimeout()
                        && Math.hypot(x - tapX, y - tapY) <= doubleTapSlop) {
                    gesture.reset();
                    lastTap = -1;
                    capture(false);
                    break;
                }
                lastTap = -1;
                gesture.down(x, y);
                capture(gesture.zoom > 1);
                if (before != null) postDelayed(compare, ViewConfiguration.getLongPressTimeout());
                break;
            case MotionEvent.ACTION_POINTER_DOWN:
            case MotionEvent.ACTION_POINTER_UP:
                removeCallbacks(compare);
                gesture.pointers(x, y, span);
                capture(true);
                break;
            case MotionEvent.ACTION_MOVE:
                gesture.move(x, y, span);
                if (!gesture.still()) removeCallbacks(compare);
                break;
            case MotionEvent.ACTION_UP:
                boolean tap = gesture.still() && !gesture.comparing
                        && event.getEventTime() - event.getDownTime() < ViewConfiguration.getTapTimeout();
                endComparison();
                if (tap) {
                    lastTap = event.getEventTime();
                    tapX = x;
                    tapY = y;
                }
                break;
        }
        invalidate();
        return true;
    }

    void endComparison() {
        removeCallbacks(compare);
        gesture.cancel();
        lastTap = -1;
        capture(false);
        invalidate();
    }

    @Override
    protected void onDetachedFromWindow() {
        endComparison();
        super.onDetachedFromWindow();
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);

        float w = getWidth();
        float h = getHeight();
        if (w <= 0f || h <= 0f) {
            return;
        }

        float radius = 14f * density;
        float inset = Math.max(1f, density);
        wellRect.set(inset, inset, w - inset, h - inset);

        wellPaint.setColor(palette.pit);
        canvas.drawRoundRect(wellRect, radius, radius, wellPaint);

        if (bitmap != null && !bitmap.isRecycled() && bitmap.getWidth() > 0 && bitmap.getHeight() > 0) {
            float pad = 10f * density;
            float availW = Math.max(1f, w - 2f * pad);
            float availH = Math.max(1f, h - 2f * pad);
            float bw = bitmap.getWidth();
            float bh = bitmap.getHeight();
            float scale = Math.min(availW / bw, availH / bh);
            gesture.layout(availW, availH, bw * scale, bh * scale);
            float drawW = bw * scale * gesture.zoom;
            float drawH = bh * scale * gesture.zoom;
            float left = (w - drawW) * 0.5f + gesture.x;
            float top = (h - drawH) * 0.5f + gesture.y;
            canvas.save();
            canvas.clipRect(pad, pad, w - pad, h - pad);

            dstRect.set(left, top, left + drawW, top + drawH);
            Bitmap frame = gesture.comparing && before != null ? before : bitmap;
            canvas.drawBitmap(frame, null, dstRect, bitmapPaint);
            canvas.restore();
        }

        borderPaint.setColor(palette.line);
        canvas.drawRoundRect(wellRect, radius, radius, borderPaint);
    }
}
