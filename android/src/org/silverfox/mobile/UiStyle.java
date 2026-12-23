package org.silverfox.mobile;

import android.content.Context;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.StateListDrawable;

/**
 * Programmatic drawables with crisp borders and high-contrast keyboard focus rings,
 * supporting live light and dark theme switching with zero external libraries.
 */
final class UiStyle {
    private UiStyle() {
    }

    static int dp(Context ctx, float dp) {
        return Math.round(dp * ctx.getResources().getDisplayMetrics().density);
    }

    static Drawable panel(Context ctx, int fillColor, int borderColor, float radiusDp) {
        GradientDrawable gd = new GradientDrawable();
        gd.setShape(GradientDrawable.RECTANGLE);
        gd.setColor(fillColor);
        gd.setCornerRadius(dp(ctx, radiusDp));
        gd.setStroke(Math.max(1, dp(ctx, 1f)), borderColor);
        return gd;
    }

    static Drawable badge(Context ctx, int fillColor, float radiusDp) {
        GradientDrawable gd = new GradientDrawable();
        gd.setShape(GradientDrawable.RECTANGLE);
        gd.setColor(fillColor);
        gd.setCornerRadius(dp(ctx, radiusDp));
        return gd;
    }

    static Drawable help(Context ctx, ThemePalette p) {
        int radius = dp(ctx, 14);
        StateListDrawable states = new StateListDrawable();
        states.addState(new int[]{android.R.attr.state_pressed}, rect(p.pressedBg, p.focusRing, dp(ctx, 2), radius));
        states.addState(new int[]{android.R.attr.state_focused}, rect(p.lift, p.focusRing, dp(ctx, 2), radius));
        states.addState(new int[]{}, rect(p.lift, p.sub, dp(ctx, 1), radius));
        return new android.graphics.drawable.InsetDrawable(states, dp(ctx, 10));
    }

    static StateListDrawable button(
            Context ctx,
            ThemePalette palette,
            boolean primary,
            boolean selected
    ) {
        int r = dp(ctx, 10f);
        int border = Math.max(1, dp(ctx, 1f));
        int focusBorder = Math.max(2, dp(ctx, 2.5f));

        int baseFill = primary ? palette.keyBg : (selected ? palette.pillBg : palette.lift);
        int pressFill = primary ? blend(palette.keyBg, palette.dark ? 0xFFFFFFFF : 0xFF000000, 0.14f) : palette.pressedBg;
        int disabledFill = blend(palette.body, baseFill, 0.45f);
        int baseStroke = selected ? palette.ink : palette.line;

        StateListDrawable states = new StateListDrawable();
        states.addState(new int[]{-android.R.attr.state_enabled}, rect(disabledFill, palette.line, border, r));
        states.addState(new int[]{android.R.attr.state_focused, android.R.attr.state_pressed}, rect(pressFill, palette.focusRing, focusBorder, r));
        states.addState(new int[]{android.R.attr.state_focused}, rect(baseFill, palette.focusRing, focusBorder, r));
        states.addState(new int[]{android.R.attr.state_pressed}, rect(pressFill, baseStroke, border, r));
        states.addState(new int[]{}, rect(baseFill, baseStroke, border, r));
        return states;
    }

    static StateListDrawable chip(
            Context ctx,
            ThemePalette palette,
            boolean selected,
            boolean accentBorder
    ) {
        int r = dp(ctx, 9f);
        int border = Math.max(1, dp(ctx, 1f));
        int focusBorder = Math.max(2, dp(ctx, 2.5f));

        int baseFill = selected ? palette.keyBg : palette.lift;
        int pressFill = selected
                ? blend(palette.keyBg, palette.dark ? 0xFFFFFFFF : 0xFF000000, 0.14f)
                : palette.pressedBg;
        int disabledFill = blend(palette.body, palette.lift, 0.4f);
        int stroke = selected ? (accentBorder ? palette.mark : palette.keyBg) : palette.line;

        StateListDrawable states = new StateListDrawable();
        states.addState(new int[]{-android.R.attr.state_enabled}, rect(disabledFill, palette.line, border, r));
        states.addState(new int[]{android.R.attr.state_focused}, rect(baseFill, palette.focusRing, focusBorder, r));
        states.addState(new int[]{android.R.attr.state_pressed}, rect(pressFill, stroke, border, r));
        states.addState(new int[]{}, rect(baseFill, stroke, border, r));
        return states;
    }

    private static GradientDrawable rect(int fill, int stroke, int strokeWidth, int radiusPx) {
        GradientDrawable gd = new GradientDrawable();
        gd.setShape(GradientDrawable.RECTANGLE);
        gd.setColor(fill);
        gd.setCornerRadius(radiusPx);
        gd.setStroke(strokeWidth, stroke);
        return gd;
    }

    static int blend(int c1, int c2, float ratio) {
        float inv = 1.0f - ratio;
        int a = Math.round(((c1 >>> 24) & 0xFF) * inv + ((c2 >>> 24) & 0xFF) * ratio);
        int r = Math.round(((c1 >>> 16) & 0xFF) * inv + ((c2 >>> 16) & 0xFF) * ratio);
        int g = Math.round(((c1 >>> 8) & 0xFF) * inv + ((c2 >>> 8) & 0xFF) * ratio);
        int b = Math.round((c1 & 0xFF) * inv + (c2 & 0xFF) * ratio);
        return (a << 24) | (r << 16) | (g << 8) | b;
    }
}
