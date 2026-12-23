package org.silverfox.mobile;

/** View-centred pixel coordinates shared by both sides of a comparison. */
final class PreviewGesture {
    private final float slop;
    private float viewW, viewH, fitW, fitH;
    private float startX, startY, lastX, lastY, span;
    private boolean down, moved, multi;
    float zoom = 1, x, y;
    boolean comparing;

    PreviewGesture(float slop) { this.slop = slop; }

    void layout(float width, float height, float fitWidth, float fitHeight) {
        viewW = width;
        viewH = height;
        fitW = fitWidth;
        fitH = fitHeight;
        clamp();
    }

    void down(float px, float py) {
        cancel();
        down = true;
        lastX = startX = px;
        lastY = startY = py;
    }

    boolean still() { return down && !multi && !moved; }
    void hold() { comparing = still(); }

    // Rebase after every pointer change. A remaining finger may pan, but may
    // never turn a pinch into a new hold, even after a detector timeout.
    void pointers(float px, float py, float distance) {
        if (!down) return;
        multi = true;
        comparing = false;
        lastX = px;
        lastY = py;
        span = distance;
    }

    void move(float px, float py, float distance) {
        if (!down) return;
        if (distance > 0 && !multi) {
            pointers(px, py, distance);
            return;
        }
        if (still() && Math.hypot(px - startX, py - startY) <= slop) return;
        moved = true;
        comparing = false;
        float next = zoom;
        if (distance > 0 && span > 0) next = Math.max(1f, Math.min(8f, zoom * distance / span));
        // Keep the image point under the previous focus beneath the new focus.
        x = px - (lastX - x) * (next / zoom);
        y = py - (lastY - y) * (next / zoom);
        zoom = next;
        clamp();
        lastX = px;
        lastY = py;
        span = distance;
    }

    private void clamp() {
        float dx = Math.max(0, (fitW * zoom - viewW) / 2);
        float dy = Math.max(0, (fitH * zoom - viewH) / 2);
        x = Math.max(-dx, Math.min(dx, x));
        y = Math.max(-dy, Math.min(dy, y));
    }

    void cancel() {
        down = multi = moved = comparing = false;
        span = 0;
    }

    void reset() {
        cancel();
        zoom = 1;
        x = y = 0;
    }
}
