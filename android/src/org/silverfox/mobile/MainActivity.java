package org.silverfox.mobile;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.DialogInterface;
import android.content.Intent;
import android.content.res.ColorStateList;
import android.content.res.Configuration;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.Settings;
import android.text.TextUtils;
import android.util.DisplayMetrics;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.widget.Button;
import android.widget.CheckBox;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.ScrollView;
import android.widget.SeekBar;
import android.widget.TextView;

import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

import org.silverfox.mobile.WireModels.CreativeHalation;

/**
 * Plain Android framework Activity implementing Silverfox's film simulation workflow:
 * Offline SAF select/save, Develop preview and full photo,
 * physical control order (Camera → Film → Print), Light mode and Dark mode,
 * full keyboard focus navigation, and rotation retention.
 */
public final class MainActivity extends Activity implements RenderController.Listener {
    private static final int REQ_OPEN_PHOTO = 1001;
    private static final int REQ_SAVE_PHOTO = 1002;

    private static final int EV_STEPS = 18; // -3.0 .. +3.0 in 1/3 stop increments (index 9 = 0.0)
    private static final int GRAIN_STEPS = (int) (WireModels.MAX_GRAIN * 10);

    private static final String STATE_DARK = "dark";
    private static final String STATE_GROUP = "group";
    private static final String STATE_INPUT_PATH = "input_path";
    private static final String STATE_INPUT_NAME = "input_name";
    private static final String STATE_FILM = "film";
    private static final String STATE_DEV = "dev";
    private static final String STATE_EV = "ev";
    private static final String STATE_HALATION = "halation";
    private static final String STATE_STRENGTH = "creative_strength";
    private static final String STATE_SPREAD = "creative_spread";
    // Legacy internal state key retained for saved Android instance-state compatibility.
    private static final String STATE_MIST = "blackMist";
    private static final String STATE_GRAIN = "grain";
    private static final String STATE_PRINT = "print";
    private static final String STATE_GRADE = "grade";
    private static final String STATE_SEED = "seed";
    private static final String STATE_PENDING_SAVE_GEN = "pending_save_gen";

    private RenderController controller;
    private RenderController.UiSnapshot lastSnapshot;
    private long pendingSaveGeneration = RenderController.NO_GENERATION;

    private boolean resumed;
    private boolean darkTheme;
    private boolean reducedMotion;
    private int selectedGroup = WireModels.FilmInfo.GROUP_ALL;
    private boolean bindingControls;
    private boolean draggingEv;
    private boolean draggingGrain;

    // Root and header
    private LinearLayout rootLayout;
    private LinearLayout headerCard;
    private TextView headerTitle;
    private TextView headerSubtitle;
    private Button openButton;
    private Button saveButton, cancelPreviewButton;
    private Button aboutButton;
    private Button themeButton;

    // Preview & status
    private LinearLayout previewColumn;
    private FrameLayout previewFrame;
    private PreviewView previewView;
    private LinearLayout emptyStateOverlay;
    private TextView emptyTitleView;
    private TextView emptyBodyView;
    private Button emptyOpenButton;

    private TextView workflowHelpView;
    private TextView renderMetaView;
    private TextView previewCaptionView;

    private Button processButton, editBatchButton, reviewButton;
    private TextView batchStatus;
    private LinearLayout busyBanner;
    private ProgressBar busySpinner;
    private TextView busyTextView;
    private Button cancelButton;

    private LinearLayout errorBanner;
    private TextView errorTextView;
    private Button retryButton;

    private LinearLayout noticeBanner;
    private TextView noticeTextView;

    // Controls: Camera -> Film -> Print
    private LinearLayout controlsPanel;
    private LinearLayout cameraCard;
    private TextView cameraSectionTitle;
    private TextView evLabelView;
    private Button evValueButton;
    private SeekBar evSeekBar;
    private TextView evHelpView;

    private LinearLayout filmCard;
    private TextView filmSectionTitle;
    private TextView stockLabelView;
    private Button stockPickerButton;
    private TextView stockHelpView;
    private LinearLayout groupChipsRow;
    private LinearLayout stockChipsRow;
    private LinearLayout developmentContainer;
    private TextView developmentLabelView;
    private LinearLayout developmentChipsRow;
    private TextView developmentHelpView;
    private TextView halationLabel, halationHelp, comparisonCaption;
    private Button halationValue, comparisonButton;
    private SeekBar halationSlider;
    private CheckBox creativeToggle;
    private TextView creativeHelp;
    private LinearLayout creativeControls;
    private CreativeSlider strengthSlider, spreadSlider;
    private PreviewView comparisonView;
    private TextView grainLabelView;
    private Button grainValueButton;
    private SeekBar grainSeekBar;
    private TextView grainHelpView;
    private TextView mistLabel;
    private LinearLayout mistLevels;

    private LinearLayout printCard;
    private TextView printSectionTitle;
    private TextView slideNoteView;
    private LinearLayout printControlsContainer;
    private TextView printLabelView;
    private Button printPickerButton;
    private TextView printHelpView;
    private LinearLayout gradeContainer;
    private TextView gradeLabelView;
    private LinearLayout gradeChipsRow;
    private TextView gradeHelpView;

    private Button resetButton;

    @SuppressWarnings("deprecation")
    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        reducedMotion = isReducedMotionEnabled();
        if (savedInstanceState != null) {
            // Ignore legacy "ko" and "mode" keys. Restore the theme and photo settings independently.
            darkTheme = savedInstanceState.getBoolean(STATE_DARK, isSystemDarkMode());
            selectedGroup = savedInstanceState.getInt(STATE_GROUP, WireModels.FilmInfo.GROUP_ALL);
        } else {
            darkTheme = isSystemDarkMode();
            selectedGroup = WireModels.FilmInfo.GROUP_ALL;
        }

        Object retained = getLastNonConfigurationInstance();
        if (retained instanceof RenderController) {
            controller = (RenderController) retained;
            long savedGen = savedInstanceState != null
                    ? savedInstanceState.getLong(STATE_PENDING_SAVE_GEN, RenderController.NO_GENERATION)
                    : RenderController.NO_GENERATION;
            pendingSaveGeneration = savedGen > RenderController.NO_GENERATION
                    ? savedGen
                    : controller.getPendingSaveGeneration();
        } else {
            controller = new RenderController(this);
            pendingSaveGeneration = RenderController.NO_GENERATION;
            if (savedInstanceState != null) {
                RenderSettings restored = new RenderSettings(
                        savedInstanceState.getString(STATE_FILM, WireModels.DEFAULT_FILM_ID),
                        savedInstanceState.getInt(STATE_DEV, 0),
                        savedInstanceState.getDouble(STATE_EV, WireModels.DEFAULT_EV),
                        savedInstanceState.getDouble(STATE_GRAIN, WireModels.DEFAULT_GRAIN),
                        savedInstanceState.getString(STATE_PRINT, null),
                        savedInstanceState.getInt(STATE_GRADE, 0),
                        savedInstanceState.getInt(STATE_SEED, WireModels.DEFAULT_SEED),
                        savedInstanceState.getDouble(STATE_HALATION, 1.0),
                        restoredCreative(savedInstanceState),
                        WireModels.BlackMist.restore(savedInstanceState.getString(STATE_MIST))
                );
                controller.restorePersistedInputIfPresent(
                        savedInstanceState.getString(STATE_INPUT_PATH, null),
                        savedInstanceState.getString(STATE_INPUT_NAME, null),
                        restored
                );
            }
        }

        buildViewHierarchy();
        applyThemeAndStrings();
        controller.attach(this);
        controller.bootstrapIfNeeded();
    }

    private static CreativeHalation restoredCreative(Bundle state) {
        if (!state.containsKey(STATE_STRENGTH) || !state.containsKey(STATE_SPREAD)) return null;
        try {
            return new CreativeHalation(state.getDouble(STATE_STRENGTH), state.getDouble(STATE_SPREAD));
        } catch (IllegalArgumentException invalidState) {
            return null;
        }
    }

    @SuppressWarnings("deprecation")
    @Override
    public Object onRetainNonConfigurationInstance() {
        return controller;
    }

    @Override
    protected void onSaveInstanceState(Bundle outState) {
        super.onSaveInstanceState(outState);
        outState.putBoolean(STATE_DARK, darkTheme);
        outState.putInt(STATE_GROUP, selectedGroup);
        long saveGenToPersist = pendingSaveGeneration > RenderController.NO_GENERATION
                ? pendingSaveGeneration
                : (controller != null ? controller.getPendingSaveGeneration() : RenderController.NO_GENERATION);
        outState.putLong(STATE_PENDING_SAVE_GEN, saveGenToPersist);

        RenderController.UiSnapshot snap = controller != null ? controller.snapshot() : lastSnapshot;
        if (snap != null) {
            if (snap.inputFile != null) {
                outState.putString(STATE_INPUT_PATH, snap.inputFile.getAbsolutePath());
            }
            if (snap.sourceDisplayName != null) {
                outState.putString(STATE_INPUT_NAME, snap.sourceDisplayName);
            }
            RenderSettings s = snap.settings;
            outState.putString(STATE_FILM, s.filmId);
            outState.putInt(STATE_DEV, s.development);
            outState.putDouble(STATE_EV, s.ev);
            outState.putDouble(STATE_HALATION, s.halation);
            if (s.creative != null) {
                outState.putDouble(STATE_STRENGTH, s.creative.strength);
                outState.putDouble(STATE_SPREAD, s.creative.spread);
            }
            outState.putString(STATE_MIST, s.blackMist.name());
            outState.putDouble(STATE_GRAIN, s.grain);
            outState.putString(STATE_PRINT, s.printId);
            outState.putInt(STATE_GRADE, s.grade);
            outState.putInt(STATE_SEED, s.seed);
        }
    }

    @Override
    protected void onPostResume() {
        super.onPostResume();
        resumed = true;
        showReadySavePicker();
    }

    @Override
    protected void onPause() {
        resumed = false;
        previewView.endComparison();
        comparisonView.endComparison();
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        if (controller != null) {
            controller.detach(this);
            if (!isChangingConfigurations()) {
                controller.shutdown();
            }
        }
        super.onDestroy();
    }

    @Override
    public boolean onKeyDown(int keyCode, KeyEvent event) {
        if (event != null && event.isCtrlPressed()) {
            if (keyCode == KeyEvent.KEYCODE_O) {
                launchOpenPhotoPicker();
                return true;
            }
            if (keyCode == KeyEvent.KEYCODE_S) {
                launchSavePhotoPicker();
                return true;
            }
        }
        if (keyCode == KeyEvent.KEYCODE_ESCAPE && lastSnapshot != null && lastSnapshot.isRendering()) {
            controller.cancelActiveRender();
            return true;
        }
        return super.onKeyDown(keyCode, event);
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == REQ_SAVE_PHOTO) {
            long expectedGen = pendingSaveGeneration;
            pendingSaveGeneration = RenderController.NO_GENERATION;
            Uri destination;
            try {
                destination = resultCode == RESULT_OK && data != null ? data.getData() : null;
            } catch (RuntimeException e) {
                controller.clearPendingSaveGeneration();
                showSimpleDialog(str().savePhoto, str().saveFailed);
                return;
            }
            if (destination == null) {
                controller.clearPendingSaveGeneration();
                return;
            }
            if (!controller.saveRenderedToUri(destination, expectedGen)) {
                controller.clearPendingSaveGeneration();
                showSimpleDialog(str().savePhoto, str().noResultToSave);
            }
            return;
        }
        if (requestCode != REQ_OPEN_PHOTO || resultCode != RESULT_OK || data == null) return;
        List<Uri> photos = new ArrayList<>();
        try {
            ClipData clip = data.getClipData();
            if (clip != null) {
                if (clip.getItemCount() > PhotoWorkflow.MAX_SELECTION) {
                    showSimpleDialog(str().openPhoto, str().selectionLimit());
                    return;
                }
                for (int i = 0; i < clip.getItemCount(); i++) {
                    Uri uri = clip.getItemAt(i).getUri();
                    if (uri != null) photos.add(uri);
                }
            }
            if (photos.isEmpty() && data.getData() != null) photos.add(data.getData());
        } catch (RuntimeException e) {
            showSimpleDialog(str().openPhoto, str().errReadFailed);
            return;
        }
        if (photos.isEmpty()) {
            showSimpleDialog(str().openPhoto, str().errReadFailed);
            return;
        }
        RenderController.UiSnapshot current = controller.snapshot();
        if (current.locked) {
            confirmDiscard(() -> controller.select(photos));
        } else {
            controller.select(photos);
        }
    }

    private Strings str() {
        return Strings.EN;
    }

    private ThemePalette pal() {
        return ThemePalette.of(darkTheme);
    }

    private boolean isSystemDarkMode() {
        int night = getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
        return night == Configuration.UI_MODE_NIGHT_YES;
    }

    private boolean isReducedMotionEnabled() {
        try {
            float scale = Settings.Global.getFloat(
                    getContentResolver(),
                    Settings.Global.ANIMATOR_DURATION_SCALE,
                    1.0f
            );
            return scale == 0.0f;
        } catch (Throwable ignored) {
            return false;
        }
    }

    private boolean isWideLayout() {
        Configuration cfg = getResources().getConfiguration();
        return cfg.orientation == Configuration.ORIENTATION_LANDSCAPE && cfg.screenWidthDp >= 640;
    }

    private void buildViewHierarchy() {
        rootLayout = new LinearLayout(this);
        rootLayout.setOrientation(LinearLayout.VERTICAL);
        rootLayout.setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
        ));

        // Edge-to-edge safe area insets (required for Android 15 / targetSdk 35)
        rootLayout.setOnApplyWindowInsetsListener(new View.OnApplyWindowInsetsListener() {
            @Override
            public WindowInsets onApplyWindowInsets(View v, WindowInsets insets) {
                int left;
                int top;
                int right;
                int bottom;
                if (Build.VERSION.SDK_INT >= 30) {
                    android.graphics.Insets sys = insets.getInsets(
                            WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout()
                    );
                    left = sys.left;
                    top = sys.top;
                    right = sys.right;
                    bottom = sys.bottom;
                } else {
                    @SuppressWarnings("deprecation")
                    int l = insets.getSystemWindowInsetLeft();
                    @SuppressWarnings("deprecation")
                    int t = insets.getSystemWindowInsetTop();
                    @SuppressWarnings("deprecation")
                    int r = insets.getSystemWindowInsetRight();
                    @SuppressWarnings("deprecation")
                    int b = insets.getSystemWindowInsetBottom();
                    left = l;
                    top = t;
                    right = r;
                    bottom = b;
                }
                int pad = UiStyle.dp(MainActivity.this, 12);
                v.setPadding(left + pad, top + pad, right + pad, bottom + pad);
                return insets;
            }
        });

        buildHeader();
        rootLayout.addView(headerCard);

        buildPreviewColumn();
        buildControlsPanel();

        if (isWideLayout()) {
            LinearLayout split = new LinearLayout(this);
            split.setOrientation(LinearLayout.HORIZONTAL);
            LinearLayout.LayoutParams splitLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, 0, 1.0f);
            splitLp.topMargin = UiStyle.dp(this, 10);
            split.setLayoutParams(splitLp);

            LinearLayout.LayoutParams leftLp = new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.MATCH_PARENT, 1.35f);
            leftLp.rightMargin = UiStyle.dp(this, 12);
            ScrollView leftScroll = new ScrollView(this);
            leftScroll.setLayoutParams(leftLp);
            leftScroll.addView(previewColumn);
            split.addView(leftScroll);

            ScrollView rightScroll = new ScrollView(this);
            rightScroll.setFillViewport(true);
            rightScroll.setLayoutParams(new LinearLayout.LayoutParams(
                    0, ViewGroup.LayoutParams.MATCH_PARENT, 1.0f));
            rightScroll.addView(controlsPanel);
            split.addView(rightScroll);

            rootLayout.addView(split);
        } else {
            ScrollView mainScroll = new ScrollView(this);
            mainScroll.setFillViewport(true);
            LinearLayout.LayoutParams scrollLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, 0, 1.0f);
            scrollLp.topMargin = UiStyle.dp(this, 10);
            mainScroll.setLayoutParams(scrollLp);

            LinearLayout stack = new LinearLayout(this);
            stack.setOrientation(LinearLayout.VERTICAL);
            stack.setLayoutParams(new ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            // Keep the photo visible while the user scrolls through the controls.
            // Short windows need the full scroll area for the chooser and errors.
            if (getResources().getConfiguration().screenHeightDp >= 600) {
                previewColumn.removeView(previewFrame);
                rootLayout.addView(previewFrame, new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, 0, 0.85f));
            }
            stack.addView(previewColumn);

            LinearLayout.LayoutParams ctrlLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            ctrlLp.topMargin = UiStyle.dp(this, 12);
            controlsPanel.setLayoutParams(ctrlLp);
            stack.addView(controlsPanel);

            mainScroll.addView(stack);
            rootLayout.addView(mainScroll);
        }

        setContentView(rootLayout);
    }

    private void buildHeader() {
        headerCard = new LinearLayout(this);
        headerCard.setOrientation(LinearLayout.VERTICAL);
        int padH = UiStyle.dp(this, 12);
        int padV = UiStyle.dp(this, 10);
        headerCard.setPadding(padH, padV, padH, padV);

        LinearLayout titleRow = new LinearLayout(this);
        titleRow.setOrientation(LinearLayout.HORIZONTAL);
        titleRow.setGravity(Gravity.CENTER_VERTICAL);

        LinearLayout titleCol = new LinearLayout(this);
        titleCol.setOrientation(LinearLayout.VERTICAL);
        titleCol.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1.0f));

        headerTitle = new TextView(this);
        headerTitle.setTextSize(TypedValue.COMPLEX_UNIT_SP, 18);
        headerTitle.setTypeface(Typeface.DEFAULT_BOLD);
        headerTitle.setSingleLine(true);
        headerTitle.setEllipsize(TextUtils.TruncateAt.END);
        titleCol.addView(headerTitle);

        headerSubtitle = new TextView(this);
        headerSubtitle.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        headerSubtitle.setSingleLine(true);
        headerSubtitle.setEllipsize(TextUtils.TruncateAt.END);
        titleCol.addView(headerSubtitle);

        titleRow.addView(titleCol);

        themeButton = makeActionButton();
        LinearLayout.LayoutParams themeLp = (LinearLayout.LayoutParams) themeButton.getLayoutParams();
        themeLp.leftMargin = UiStyle.dp(this, 6);
        themeButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                darkTheme = !darkTheme;
                applyThemeAndStrings();
                if (lastSnapshot != null) {
                    bindSnapshot(lastSnapshot);
                }
            }
        });
        titleRow.addView(themeButton);

        headerCard.addView(titleRow);

        HorizontalScrollView actionScroll = new HorizontalScrollView(this);
        actionScroll.setHorizontalScrollBarEnabled(false);
        LinearLayout.LayoutParams scrollLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        scrollLp.topMargin = UiStyle.dp(this, 8);
        actionScroll.setLayoutParams(scrollLp);

        LinearLayout actionRow = new LinearLayout(this);
        actionRow.setOrientation(LinearLayout.HORIZONTAL);
        actionRow.setGravity(Gravity.CENTER_VERTICAL);

        openButton = makeActionButton();
        openButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                launchOpenPhotoPicker();
            }
        });
        actionRow.addView(openButton);

        saveButton = makeActionButton();
        LinearLayout.LayoutParams saveLp = (LinearLayout.LayoutParams) saveButton.getLayoutParams();
        saveLp.leftMargin = UiStyle.dp(this, 8);
        saveButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                launchSavePhotoPicker();
            }
        });
        actionRow.addView(saveButton);

        // Keep live updates out of the scrollable settings so the control
        // under the user's finger stays in place while the preview renders.
        cancelPreviewButton = makeActionButton();
        cancelPreviewButton.setLayoutParams(new LinearLayout.LayoutParams(saveLp));
        cancelPreviewButton.setVisibility(View.GONE);
        cancelPreviewButton.setOnClickListener(v -> controller.cancelActiveRender());
        actionRow.addView(cancelPreviewButton);

        aboutButton = makeActionButton();
        LinearLayout.LayoutParams aboutLp = (LinearLayout.LayoutParams) aboutButton.getLayoutParams();
        aboutLp.leftMargin = UiStyle.dp(this, 8);
        aboutButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                showAboutSourcesDialog();
            }
        });
        actionRow.addView(aboutButton);

        actionScroll.addView(actionRow);
        headerCard.addView(actionScroll);
    }

    private void buildPreviewColumn() {
        previewColumn = new LinearLayout(this);
        previewColumn.setOrientation(LinearLayout.VERTICAL);

        workflowHelpView = new TextView(this);
        workflowHelpView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        LinearLayout.LayoutParams mhLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        mhLp.topMargin = UiStyle.dp(this, 6);
        mhLp.bottomMargin = UiStyle.dp(this, 8);
        workflowHelpView.setLayoutParams(mhLp);
        previewColumn.addView(workflowHelpView);

        // Photo well + empty state overlay
        previewFrame = new FrameLayout(this);
        LinearLayout.LayoutParams frameLp;
        if (isWideLayout()) {
            frameLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT,
                    Math.max(UiStyle.dp(this, 240), Math.round(getResources().getDisplayMetrics().heightPixels * 0.48f)));
        } else {
            DisplayMetrics dm = getResources().getDisplayMetrics();
            int wellH = Math.max(UiStyle.dp(this, 260), Math.min(UiStyle.dp(this, 440), Math.round(dm.heightPixels * 0.42f)));
            frameLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, wellH);
        }
        previewFrame.setLayoutParams(frameLp);

        previewView = new PreviewView(this);
        previewView.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        previewFrame.addView(previewView);

        emptyStateOverlay = new LinearLayout(this);
        emptyStateOverlay.setOrientation(LinearLayout.VERTICAL);
        emptyStateOverlay.setGravity(Gravity.CENTER);
        int emptyPad = UiStyle.dp(this, 24);
        emptyStateOverlay.setPadding(emptyPad, emptyPad, emptyPad, emptyPad);
        emptyStateOverlay.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        emptyTitleView = new TextView(this);
        emptyTitleView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 22);
        emptyTitleView.setTypeface(Typeface.DEFAULT_BOLD);
        emptyTitleView.setGravity(Gravity.CENTER);
        emptyStateOverlay.addView(emptyTitleView);

        emptyBodyView = new TextView(this);
        emptyBodyView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14);
        emptyBodyView.setGravity(Gravity.CENTER);
        LinearLayout.LayoutParams ebLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        ebLp.topMargin = UiStyle.dp(this, 8);
        ebLp.bottomMargin = UiStyle.dp(this, 16);
        emptyBodyView.setLayoutParams(ebLp);
        emptyStateOverlay.addView(emptyBodyView);

        emptyOpenButton = makeActionButton();
        emptyOpenButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                launchOpenPhotoPicker();
            }
        });
        emptyStateOverlay.addView(emptyOpenButton);

        previewFrame.addView(emptyStateOverlay);
        previewColumn.addView(previewFrame);

        previewCaptionView = new TextView(this);
        previewCaptionView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        LinearLayout.LayoutParams pcLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        pcLp.topMargin = UiStyle.dp(this, 6);
        previewCaptionView.setLayoutParams(pcLp);
        previewColumn.addView(previewCaptionView);

        renderMetaView = new TextView(this);
        renderMetaView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        LinearLayout.LayoutParams rmLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        rmLp.topMargin = UiStyle.dp(this, 2);
        renderMetaView.setLayoutParams(rmLp);
        previewColumn.addView(renderMetaView);

        LinearLayout actions = new LinearLayout(this);
        actions.setOrientation(LinearLayout.HORIZONTAL);
        processButton = makeSegmentButton();
        processButton.setOnClickListener(v -> requestProcess());
        actions.addView(processButton);
        editBatchButton = makeSegmentButton();
        editBatchButton.setOnClickListener(v -> {
            long id = lastSnapshot.currentGeneration;
            confirmDiscard(() -> controller.discardBatch(id));
        });
        actions.addView(editBatchButton);
        previewColumn.addView(actions);
        addTopMargin(actions, 8);

        // Busy banner with Cancel
        busyBanner = new LinearLayout(this);
        busyBanner.setOrientation(LinearLayout.HORIZONTAL);
        busyBanner.setGravity(Gravity.CENTER_VERTICAL);
        int bPad = UiStyle.dp(this, 10);
        busyBanner.setPadding(bPad, bPad, bPad, bPad);
        LinearLayout.LayoutParams bbLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        bbLp.topMargin = UiStyle.dp(this, 8);
        busyBanner.setLayoutParams(bbLp);
        busyBanner.setVisibility(View.GONE);

        busySpinner = new ProgressBar(this, null, android.R.attr.progressBarStyleSmall);
        busySpinner.setIndeterminate(true);
        if (reducedMotion) {
            busySpinner.setVisibility(View.GONE);
        }
        busyBanner.addView(busySpinner);

        busyTextView = new TextView(this);
        busyTextView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        LinearLayout.LayoutParams btLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1.0f);
        btLp.leftMargin = UiStyle.dp(this, 8);
        btLp.rightMargin = UiStyle.dp(this, 8);
        busyTextView.setLayoutParams(btLp);
        busyBanner.addView(busyTextView);

        cancelButton = makeActionButton();
        cancelButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                controller.cancelActiveRender();
            }
        });
        busyBanner.addView(cancelButton);
        previewColumn.addView(busyBanner);

        // Error banner with Retry
        errorBanner = new LinearLayout(this);
        errorBanner.setOrientation(LinearLayout.HORIZONTAL);
        errorBanner.setGravity(Gravity.CENTER_VERTICAL);
        errorBanner.setPadding(bPad, bPad, bPad, bPad);
        LinearLayout.LayoutParams errLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        errLp.topMargin = UiStyle.dp(this, 8);
        errorBanner.setLayoutParams(errLp);
        errorBanner.setVisibility(View.GONE);

        errorTextView = new TextView(this);
        errorTextView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        LinearLayout.LayoutParams etLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1.0f);
        etLp.rightMargin = UiStyle.dp(this, 8);
        errorTextView.setLayoutParams(etLp);
        errorBanner.addView(errorTextView);

        retryButton = makeActionButton();
        retryButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                if (lastSnapshot.error != null
                        && lastSnapshot.error.category == RenderController.ErrorCategory.SAVE_FAILED) {
                    launchSavePhotoPicker();
                } else {
                    controller.retryLastFailure();
                }
            }
        });
        errorBanner.addView(retryButton);
        previewColumn.addView(errorBanner);

        // Info / notice banner (cancelled, saved)
        noticeBanner = new LinearLayout(this);
        noticeBanner.setOrientation(LinearLayout.HORIZONTAL);
        noticeBanner.setGravity(Gravity.CENTER_VERTICAL);
        noticeBanner.setPadding(bPad, bPad, bPad, bPad);
        LinearLayout.LayoutParams ntLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        ntLp.topMargin = UiStyle.dp(this, 8);
        noticeBanner.setLayoutParams(ntLp);
        noticeBanner.setVisibility(View.GONE);

        noticeTextView = new TextView(this);
        noticeTextView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        noticeBanner.addView(noticeTextView);
        previewColumn.addView(noticeBanner);
        reviewButton = makeActionButton();
        reviewButton.setOnClickListener(v -> reviewBatch());
        previewColumn.addView(reviewButton);
        batchStatus = makeHelpText();
        previewColumn.addView(batchStatus);
    }

    private void buildControlsPanel() {
        controlsPanel = new LinearLayout(this);
        controlsPanel.setOrientation(LinearLayout.VERTICAL);

        // 1. CAMERA SECTION
        cameraCard = makeSectionCard();
        cameraSectionTitle = makeSectionHeading();
        cameraCard.addView(cameraSectionTitle);

        LinearLayout evHeader = new LinearLayout(this);
        evHeader.setOrientation(LinearLayout.HORIZONTAL);
        evHeader.setGravity(Gravity.CENTER_VERTICAL);
        evLabelView = makeControlLabel();
        evLabelView.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1.0f));
        evHeader.addView(evLabelView);

        evValueButton = makeValueResetButton();
        evValueButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                applyEv(WireModels.DEFAULT_EV);
            }
        });
        evHeader.addView(evValueButton);
        cameraCard.addView(evHeader);

        evSeekBar = new SeekBar(this);
        evSeekBar.setMax(EV_STEPS);
        evSeekBar.setProgress(EV_STEPS / 2);
        evSeekBar.setMinimumHeight(UiStyle.dp(this, 48));
        evSeekBar.setFocusable(true);
        evSeekBar.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            @Override
            public void onProgressChanged(SeekBar seekBar, int progress, boolean fromUser) {
                if (bindingControls || !fromUser) {
                    return;
                }
                double ev = evFromProgress(progress);
                updateEvReadout(ev);
                if (!draggingEv) {
                    applyEv(ev);
                }
            }

            @Override
            public void onStartTrackingTouch(SeekBar seekBar) {
                draggingEv = true;
            }

            @Override
            public void onStopTrackingTouch(SeekBar seekBar) {
                draggingEv = false;
                applyEv(evFromProgress(seekBar.getProgress()));
            }
        });
        cameraCard.addView(evSeekBar);

        evHelpView = makeHelpText();
        cameraCard.addView(evHelpView);


        // 2. FILM SECTION
        filmCard = makeSectionCard();
        filmSectionTitle = makeSectionHeading();
        filmCard.addView(filmSectionTitle);

        stockLabelView = makeControlLabel();
        filmCard.addView(stockLabelView);

        stockPickerButton = makeSelectorButton();
        stockPickerButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                showFilmPickerDialog();
            }
        });
        filmCard.addView(stockPickerButton);

        HorizontalScrollView groupScroll = new HorizontalScrollView(this);
        groupScroll.setHorizontalScrollBarEnabled(false);
        addTopMargin(groupScroll, 8);
        groupChipsRow = new LinearLayout(this);
        groupChipsRow.setOrientation(LinearLayout.HORIZONTAL);
        groupScroll.addView(groupChipsRow);
        filmCard.addView(groupScroll);

        HorizontalScrollView stockScroll = new HorizontalScrollView(this);
        stockScroll.setHorizontalScrollBarEnabled(false);
        addTopMargin(stockScroll, 6);
        stockChipsRow = new LinearLayout(this);
        stockChipsRow.setOrientation(LinearLayout.HORIZONTAL);
        stockScroll.addView(stockChipsRow);
        filmCard.addView(stockScroll);

        stockHelpView = makeHelpText();
        filmCard.addView(stockHelpView);

        LinearLayout grainHeader = new LinearLayout(this);
        grainHeader.setOrientation(LinearLayout.HORIZONTAL);
        grainHeader.setGravity(Gravity.CENTER_VERTICAL);
        addTopMargin(grainHeader, 12);
        grainLabelView = makeControlLabel();
        grainLabelView.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1.0f));
        grainHeader.addView(grainLabelView);

        grainValueButton = makeValueResetButton();
        grainValueButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                applyGrain(WireModels.DEFAULT_GRAIN);
            }
        });
        grainHeader.addView(grainValueButton);
        filmCard.addView(grainHeader);

        grainSeekBar = new SeekBar(this);
        grainSeekBar.setMax(GRAIN_STEPS);
        grainSeekBar.setProgress(progressFromGrain(WireModels.DEFAULT_GRAIN));
        grainSeekBar.setMinimumHeight(UiStyle.dp(this, 48));
        grainSeekBar.setFocusable(true);
        grainSeekBar.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            @Override
            public void onProgressChanged(SeekBar seekBar, int progress, boolean fromUser) {
                if (bindingControls || !fromUser || !seekBar.isEnabled()) {
                    return;
                }
                double grain = grainFromProgress(progress);
                updateGrainReadout(grain);
                if (!draggingGrain) {
                    applyGrain(grain);
                }
            }

            @Override
            public void onStartTrackingTouch(SeekBar seekBar) {
                draggingGrain = true;
            }

            @Override
            public void onStopTrackingTouch(SeekBar seekBar) {
                draggingGrain = false;
                if (seekBar.isEnabled()) {
                    applyGrain(grainFromProgress(seekBar.getProgress()));
                }
            }
        });
        filmCard.addView(grainSeekBar);

        grainHelpView = makeHelpText();
        filmCard.addView(grainHelpView);

        mistLabel = makeControlLabel();
        mistLabel.setText(str().diffusionFilterLabel);
        filmCard.addView(mistLabel);
        addTopMargin(mistLabel, 12);
        mistLevels = new LinearLayout(this);
        mistLevels.setOrientation(LinearLayout.HORIZONTAL);
        for (WireModels.BlackMist level : WireModels.BlackMist.values()) {
            Button button = makeSegmentButton();
            button.setText(level.label);
            button.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
            button.setPadding(0, 0, 0, 0);
            button.setContentDescription(str().diffusionFilterOption(level.label));
            button.setOnClickListener(v -> controller.updateSettings(controller.snapshot().settings.withBlackMist(level)));
            mistLevels.addView(button);
        }
        filmCard.addView(mistLevels);

        // Development (shown only when film has > 1 development)
        developmentContainer = new LinearLayout(this);
        developmentContainer.setOrientation(LinearLayout.VERTICAL);
        addTopMargin(developmentContainer, 12);
        developmentLabelView = makeControlLabel();
        developmentContainer.addView(developmentLabelView);
        HorizontalScrollView devScroll = new HorizontalScrollView(this);
        devScroll.setHorizontalScrollBarEnabled(false);
        addTopMargin(devScroll, 6);
        developmentChipsRow = new LinearLayout(this);
        developmentChipsRow.setOrientation(LinearLayout.HORIZONTAL);
        devScroll.addView(developmentChipsRow);
        developmentContainer.addView(devScroll);
        developmentHelpView = makeHelpText();
        developmentContainer.addView(developmentHelpView);
        filmCard.addView(developmentContainer);

        LinearLayout haloHeader = new LinearLayout(this);
        haloHeader.setGravity(Gravity.CENTER_VERTICAL);
        addTopMargin(haloHeader, 12);
        halationLabel = makeControlLabel();
        haloHeader.addView(halationLabel, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1));
        halationValue = makeValueResetButton();
        halationValue.setOnClickListener(v -> applyHalation(1));
        haloHeader.addView(halationValue);
        filmCard.addView(haloHeader);
        halationSlider = new SeekBar(this);
        halationSlider.setMax(50);
        halationSlider.setMinimumHeight(UiStyle.dp(this, 48));
        halationSlider.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            @Override public void onProgressChanged(SeekBar bar, int step, boolean user) {
                if (user && !bindingControls && bar.isEnabled()) applyHalation(step / 10.0);
            }
            @Override public void onStartTrackingTouch(SeekBar bar) {}
            @Override public void onStopTrackingTouch(SeekBar bar) {}
        });
        filmCard.addView(halationSlider);
        halationHelp = makeHelpText();
        filmCard.addView(halationHelp);
        creativeToggle = new CheckBox(this);
        creativeToggle.setMinimumHeight(UiStyle.dp(this, 48));
        creativeToggle.setOnCheckedChangeListener((button, checked) -> {
            if (bindingControls || !button.isEnabled()) return;
            RenderSettings s = controller.snapshot().settings;
            controller.updateSettings(s.withCreative(checked ? CreativeHalation.DEFAULT : null));
        });
        filmCard.addView(creativeToggle);
        creativeHelp = makeHelpText();
        filmCard.addView(creativeHelp);
        creativeControls = new LinearLayout(this);
        creativeControls.setOrientation(LinearLayout.VERTICAL);
        filmCard.addView(creativeControls);
        strengthSlider = new CreativeSlider(true);
        spreadSlider = new CreativeSlider(false);
        comparisonButton = makeActionButton();
        comparisonButton.setOnClickListener(v -> controller.toggleComparison());
        filmCard.addView(comparisonButton);
        addTopMargin(comparisonButton, 8);
        comparisonCaption = makeHelpText();
        filmCard.addView(comparisonCaption);
        comparisonView = new PreviewView(this);
        filmCard.addView(comparisonView, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, UiStyle.dp(this, 248)));

        controlsPanel.addView(filmCard);
        controlsPanel.addView(cameraCard);
        addTopMargin(cameraCard, 10);

        // 3. PRINT SECTION
        printCard = makeSectionCard();
        addTopMargin(printCard, 10);
        printSectionTitle = makeSectionHeading();
        printCard.addView(printSectionTitle);

        slideNoteView = makeHelpText();
        slideNoteView.setVisibility(View.GONE);
        printCard.addView(slideNoteView);

        printControlsContainer = new LinearLayout(this);
        printControlsContainer.setOrientation(LinearLayout.VERTICAL);

        printLabelView = makeControlLabel();
        printControlsContainer.addView(printLabelView);

        printPickerButton = makeSelectorButton();
        printPickerButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                showPrintPickerDialog();
            }
        });
        printControlsContainer.addView(printPickerButton);

        printHelpView = makeHelpText();
        printControlsContainer.addView(printHelpView);

        gradeContainer = new LinearLayout(this);
        gradeContainer.setOrientation(LinearLayout.VERTICAL);
        addTopMargin(gradeContainer, 12);
        gradeLabelView = makeControlLabel();
        gradeContainer.addView(gradeLabelView);
        HorizontalScrollView gradeScroll = new HorizontalScrollView(this);
        gradeScroll.setHorizontalScrollBarEnabled(false);
        addTopMargin(gradeScroll, 6);
        gradeChipsRow = new LinearLayout(this);
        gradeChipsRow.setOrientation(LinearLayout.HORIZONTAL);
        gradeScroll.addView(gradeChipsRow);
        gradeContainer.addView(gradeScroll);
        gradeHelpView = makeHelpText();
        gradeContainer.addView(gradeHelpView);
        printControlsContainer.addView(gradeContainer);

        printCard.addView(printControlsContainer);
        controlsPanel.addView(printCard);

        // 4. RESET BUTTON
        resetButton = makeActionButton();
        LinearLayout.LayoutParams resetLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        resetLp.topMargin = UiStyle.dp(this, 12);
        resetLp.bottomMargin = UiStyle.dp(this, 12);
        resetButton.setLayoutParams(resetLp);
        resetButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                controller.resetToRealFilm();
            }
        });
        controlsPanel.addView(resetButton);
    }

    private LinearLayout makeSectionCard() {
        LinearLayout card = new LinearLayout(this);
        card.setOrientation(LinearLayout.VERTICAL);
        int pad = UiStyle.dp(this, 14);
        card.setPadding(pad, pad, pad, pad);
        card.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return card;
    }

    private TextView makeSectionHeading() {
        TextView tv = new TextView(this);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        tv.setTypeface(Typeface.DEFAULT_BOLD);
        tv.setAllCaps(true);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.bottomMargin = UiStyle.dp(this, 8);
        tv.setLayoutParams(lp);
        return tv;
    }

    private TextView makeControlLabel() {
        TextView tv = new TextView(this);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        tv.setTypeface(Typeface.DEFAULT_BOLD);
        return tv;
    }

    private TextView makeHelpText() {
        TextView tv = new TextView(this);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.topMargin = UiStyle.dp(this, 4);
        tv.setLayoutParams(lp);
        return tv;
    }

    private Button makeActionButton() {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14);
        b.setTypeface(Typeface.DEFAULT_BOLD);
        b.setMinHeight(UiStyle.dp(this, 48));
        b.setMinimumHeight(UiStyle.dp(this, 48));
        b.setMinWidth(UiStyle.dp(this, 48));
        b.setPadding(UiStyle.dp(this, 14), UiStyle.dp(this, 8), UiStyle.dp(this, 14), UiStyle.dp(this, 8));
        b.setFocusable(true);
        b.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return b;
    }

    private Button makeSegmentButton() {
        Button b = makeActionButton();
        b.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1.0f));
        return b;
    }

    private Button makeValueResetButton() {
        Button b = makeActionButton();
        b.setMinHeight(UiStyle.dp(this, 40));
        b.setMinimumHeight(UiStyle.dp(this, 40));
        b.setPadding(UiStyle.dp(this, 10), UiStyle.dp(this, 4), UiStyle.dp(this, 10), UiStyle.dp(this, 4));
        return b;
    }

    private Button makeSelectorButton() {
        Button b = makeActionButton();
        b.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.topMargin = UiStyle.dp(this, 6);
        b.setLayoutParams(lp);
        return b;
    }

    private void addTopMargin(View view, int dp) {
        LinearLayout.LayoutParams lp = (LinearLayout.LayoutParams) view.getLayoutParams();
        if (lp == null) {
            lp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        }
        lp.topMargin = UiStyle.dp(this, dp);
        view.setLayoutParams(lp);
    }

    private void applyThemeAndStrings() {
        ThemePalette p = pal();
        Strings w = str();

        rootLayout.setBackgroundColor(p.body);
        updateSystemBars(p);

        headerCard.setBackground(UiStyle.panel(this, p.lift, p.line, 12));
        headerTitle.setTextColor(p.ink);
        headerSubtitle.setTextColor(p.sub);

        styleButton(openButton, p, true, false);
        openButton.setText(w.openPhoto);
        openButton.setContentDescription(w.openPhoto);

        styleButton(saveButton, p, false, false);
        saveButton.setText(w.savePhoto);
        saveButton.setContentDescription(w.savePhoto);

        styleButton(aboutButton, p, false, false);
        aboutButton.setText("About");
        styleButton(cancelPreviewButton, p, false, false);
        cancelPreviewButton.setText("Cancel preview");
        aboutButton.setContentDescription(w.aboutSources);

        styleButton(themeButton, p, false, false);
        themeButton.setText(darkTheme ? w.lightMode : w.darkMode);
        themeButton.setContentDescription(darkTheme ? w.lightMode : w.darkMode);

        workflowHelpView.setTextColor(p.sub);
        batchStatus.setTextColor(p.ink);
        previewCaptionView.setTextColor(p.sub);
        renderMetaView.setTextColor(p.sub);

        previewView.setPalette(p);
        emptyTitleView.setText(w.emptyTitle);
        emptyTitleView.setTextColor(p.ink);
        emptyBodyView.setText(w.emptyBody);
        emptyBodyView.setTextColor(p.sub);
        styleButton(emptyOpenButton, p, true, false);
        emptyOpenButton.setText(w.openPhoto);

        busyBanner.setBackground(UiStyle.panel(this, p.lift, p.line, 10));
        busyTextView.setTextColor(p.ink);
        styleButton(cancelButton, p, false, false);
        cancelButton.setText(w.cancel);

        errorBanner.setBackground(UiStyle.panel(this, p.errorBg, p.errorInk, 10));
        errorTextView.setTextColor(p.errorInk);
        styleButton(retryButton, p, true, false);
        retryButton.setText(w.retry);

        noticeBanner.setBackground(UiStyle.panel(this, p.lift, p.line, 10));
        noticeTextView.setTextColor(p.ink);

        cameraCard.setBackground(UiStyle.panel(this, p.lift, p.line, 12));
        cameraSectionTitle.setText(w.sectionCamera);
        cameraSectionTitle.setTextColor(p.sub);
        evLabelView.setText(w.exposureLabel);
        evLabelView.setTextColor(p.ink);
        evHelpView.setText(w.exposureHelp);
        evHelpView.setTextColor(p.sub);
        tintSeekBar(evSeekBar, p, true);

        filmCard.setBackground(UiStyle.panel(this, p.lift, p.line, 12));
        filmSectionTitle.setText(w.sectionFilm);
        filmSectionTitle.setTextColor(p.sub);
        stockLabelView.setText(w.filmStockLabel);
        stockLabelView.setTextColor(p.ink);
        stockHelpView.setText(w.filmStockHelp);
        stockHelpView.setTextColor(p.sub);
        styleButton(stockPickerButton, p, false, false);

        developmentLabelView.setText(w.developmentLabel);
        developmentLabelView.setTextColor(p.ink);
        developmentHelpView.setText(w.developmentHelp);
        developmentHelpView.setTextColor(p.sub);

        grainLabelView.setText(w.grainLabel);
        grainLabelView.setTextColor(p.ink);
        grainHelpView.setText(w.grainHelp);
        grainHelpView.setTextColor(p.sub);

        mistLabel.setText(w.diffusionFilterLabel);
        mistLabel.setTextColor(p.ink);

        printCard.setBackground(UiStyle.panel(this, p.lift, p.line, 12));
        printSectionTitle.setText(w.sectionPrint);
        printSectionTitle.setTextColor(p.sub);
        slideNoteView.setText(w.slideNoPrint);
        slideNoteView.setTextColor(p.sub);
        printLabelView.setText(w.printLabel);
        printLabelView.setTextColor(p.ink);
        printHelpView.setText(w.printHelp);
        printHelpView.setTextColor(p.sub);
        styleButton(printPickerButton, p, false, false);
        gradeLabelView.setText(w.gradeLabel);
        gradeLabelView.setTextColor(p.ink);
        gradeHelpView.setText(w.gradeHelp);
        gradeHelpView.setTextColor(p.sub);

        styleButton(resetButton, p, false, false);
        resetButton.setText(w.resetRealFilm);
    }

    private void updateSystemBars(ThemePalette p) {
        if (getWindow() == null) {
            return;
        }
        getWindow().setStatusBarColor(p.body);
        getWindow().setNavigationBarColor(p.body);
        View decor = getWindow().getDecorView();
        if (Build.VERSION.SDK_INT >= 30) {
            WindowInsetsController ctrl = decor.getWindowInsetsController();
            if (ctrl != null) {
                int mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                        | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                ctrl.setSystemBarsAppearance(p.dark ? 0 : mask, mask);
            }
        } else {
            @SuppressWarnings("deprecation")
            int flags = decor.getSystemUiVisibility();
            @SuppressWarnings("deprecation")
            int lightFlags = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
            @SuppressWarnings("deprecation")
            int updated = p.dark ? (flags & ~lightFlags) : (flags | lightFlags);
            @SuppressWarnings("deprecation")
            int unused = updated;
            decor.setSystemUiVisibility(unused);
        }
    }

    private void styleButton(Button b, ThemePalette p, boolean primary, boolean selected) {
        b.setBackground(UiStyle.button(this, p, primary, selected));
        int textColor = primary ? p.keyInk : p.ink;
        b.setTextColor(b.isEnabled() ? textColor : UiStyle.blend(p.body, textColor, 0.45f));
    }

    private void tintSeekBar(SeekBar sb, ThemePalette p, boolean enabled) {
        int thumbColor = enabled ? p.ink : p.sub;
        int trackColor = enabled ? p.mark : p.sub;
        sb.setThumbTintList(ColorStateList.valueOf(thumbColor));
        sb.setProgressTintList(ColorStateList.valueOf(trackColor));
        sb.setProgressBackgroundTintList(ColorStateList.valueOf(p.line));
        sb.setAlpha(enabled ? 1.0f : 0.45f);
    }

    @Override
    public void onSnapshot(RenderController.UiSnapshot snap) {
        lastSnapshot = snap;
        bindSnapshot(snap);
        if (resumed) showReadySavePicker();
    }

    private void bindSnapshot(RenderController.UiSnapshot snap) {
        bindingControls = true;
        try {
            Strings w = str();
            ThemePalette p = pal();
            RenderSettings s = snap.settings;
            WireModels.Catalog catalog = snap.catalog;
            WireModels.FilmInfo film = catalog != null ? catalog.findFilm(s.filmId) : null;

            // Header title & subtitle
            if (film != null) {
                headerTitle.setText(film.cleanName());
                StringBuilder sub = new StringBuilder();
                sub.append(film.maker);
                if (!film.isoLabel().isEmpty()) {
                    sub.append(" · ").append(film.isoLabel());
                }
                sub.append(" · ").append(film.process);
                if (!film.isMeasured()) {
                    sub.append(" · ").append(w.estimated);
                }
                if (snap.sourceDisplayName != null) {
                    sub.append(" · ").append(snap.sourceDisplayName);
                }
                headerSubtitle.setText(sub.toString());
            } else {
                headerTitle.setText(w.appName);
                headerSubtitle.setText(snap.sourceDisplayName != null ? snap.sourceDisplayName : w.noPhoto);
            }

            // Save button enabled only when the current generation's render matches active settings and controller is idle
            boolean idle = snap.busy == RenderController.BusyState.IDLE;
            openButton.setEnabled(snap.canChoose);
            emptyOpenButton.setEnabled(snap.canChoose);
            styleButton(openButton, p, true, false);
            styleButton(emptyOpenButton, p, true, false);
            boolean previewing = !snap.batch && snap.busy == RenderController.BusyState.RENDERING_STATISTICAL;
            cancelPreviewButton.setVisibility(previewing ? View.VISIBLE : View.GONE);
            saveButton.setVisibility(previewing ? View.GONE : View.VISIBLE);
            saveButton.setEnabled(snap.canSave);
            String saveLabel = w.saveAction(snap.batch);
            saveButton.setText(saveLabel);
            saveButton.setContentDescription(saveLabel);
            styleButton(saveButton, p, false, false);

            workflowHelpView.setText(w.workflow(snap.batch, saveLabel));
            workflowHelpView.setVisibility(snap.inputFile == null ? View.VISIBLE : View.GONE);

            controlsPanel.setVisibility(snap.locked || snap.busy == RenderController.BusyState.PREPARING_PHOTO
                    || snap.busy == RenderController.BusyState.SAVING
                    || snap.busy == RenderController.BusyState.IMPORTING_PHOTO ? View.GONE : View.VISIBLE);
            boolean retry = snap.batch && snap.request != null;
            processButton.setText(retry ? w.retryRemaining()
                    : w.process(snap.batch));
            boolean manual = snap.batch || snap.noticeKind == RenderController.NoticeKind.CANCELLED;
            processButton.setVisibility(manual && !snap.complete ? View.VISIBLE : View.GONE);
            processButton.setEnabled(idle && (snap.inputFile != null || snap.batch));
            styleButton(processButton, p, true, false);
            editBatchButton.setVisibility(snap.locked && idle ? View.VISIBLE : View.GONE);
            editBatchButton.setText(w.editBatch());
            styleButton(editBatchButton, p, false, false);
            reviewButton.setVisibility(snap.batch && idle && snap.successes > 0 ? View.VISIBLE : View.GONE);
            reviewButton.setText(w.review());
            styleButton(reviewButton, p, false, false);
            batchStatus.setVisibility(snap.batch ? View.VISIBLE : View.GONE);
            if (snap.batch) batchStatus.setText(w.batchSummary(snap.items, snap.successes));

            // Preview image & empty state
            if (snap.rendered != null && snap.rendered.bitmap != null) {
                previewFrame.setVisibility(View.VISIBLE);
                emptyStateOverlay.setVisibility(View.GONE);
                previewView.setRenderedImage(snap.rendered.bitmap, snap.before, w.previewAltStatistical);
                previewCaptionView.setVisibility(snap.before == null ? View.GONE : View.VISIBLE);
                previewCaptionView.setText(w.holdBefore());
                renderMetaView.setVisibility(View.VISIBLE);
                WireModels.RenderResult result = snap.rendered.result;
                if (!snap.batch && snap.plan != null) {
                    String sizes = w.previewSize(snap.plan.dimensions(1),
                            snap.successes == 0 ? null : snap.items.get(0).result);
                    renderMetaView.setText(sizes + result.width + " × " + result.height);
                    if (snap.previousPhoto) previewCaptionView.setText(previewing ? w.updatingPreview() : w.previousDevelop());
                } else {
                    renderMetaView.setText(snap.rendered.name + " · " + w.formatRenderSummary(result, catalog));
                }
            } else {
                previewView.setRenderedImage(snap.before, null, snap.before == null ? w.noPhoto : w.original());
                boolean empty = snap.inputFile == null && !snap.batch;
                previewFrame.setVisibility(snap.batch ? View.GONE : View.VISIBLE);
                emptyStateOverlay.setVisibility(empty ? View.VISIBLE : View.GONE);
                previewCaptionView.setVisibility(empty ? View.GONE : View.VISIBLE);
                previewCaptionView.setText(snap.batch ? w.selection(snap.items.size())
                        : snap.plan != null && snap.plan.sensor != null ? w.sensorPreview(snap.plan.sensor) : w.original());
                boolean showPlan = snap.plan != null;
                renderMetaView.setVisibility(showPlan ? View.VISIBLE : View.GONE);
                if (showPlan) renderMetaView.setText(previewing ? w.updatingPreview() : w.exportSize(snap.plan.dimensions(1)));
            }

            busySpinner.setVisibility(reducedMotion ? View.GONE : View.VISIBLE);

            // Busy banner
            if (!previewing && snap.busy != RenderController.BusyState.IDLE) {
                busyBanner.setVisibility(View.VISIBLE);
                switch (snap.busy) {
                    case LOADING_PROFILES:
                        busyTextView.setText(w.loadingProfiles);
                        break;
                    case IMPORTING_PHOTO:
                    case REVIEWING:
                        busyTextView.setText(w.loadingPhoto);
                        break;
                    case PREPARING_PHOTO:
                        busyTextView.setText(w.renderingPhoto() + " · " + snap.plan.dimensions(snap.exportFactor));
                        break;
                    case SAVING:
                        busyTextView.setText(w.savingPhoto);
                        break;
                    default:
                        busyTextView.setText(w.developingStatistical);
                        break;
                }
                if (snap.batch && snap.isRendering()) {
                    busyTextView.setText((snap.workingIndex + 1) + " / " + snap.items.size()
                            + " · " + busyTextView.getText());
                }
                cancelButton.setVisibility(snap.isRendering() || snap.busy == RenderController.BusyState.IMPORTING_PHOTO
                        ? View.VISIBLE : View.GONE);
            } else {
                busyBanner.setVisibility(View.GONE);
            }

            // Error banner
            if (snap.error != null) {
                errorBanner.setVisibility(View.VISIBLE);
                errorTextView.setText(formatErrorMessage(snap.error, w));
                retryButton.setVisibility(snap.error.retryable ? View.VISIBLE : View.GONE);
            } else {
                errorBanner.setVisibility(View.GONE);
            }

            // Notice banner
            if (snap.noticeKind == RenderController.NoticeKind.CANCELLED) {
                noticeBanner.setVisibility(View.VISIBLE);
                noticeTextView.setText(w.renderCancelled);
            } else if (snap.noticeKind == RenderController.NoticeKind.SAVED) {
                noticeBanner.setVisibility(View.VISIBLE);
                noticeTextView.setText(w.saved(snap.savedName));
            } else {
                noticeBanner.setVisibility(View.GONE);
            }

            // Camera: Exposure
            if (!draggingEv) {
                evSeekBar.setProgress(progressFromEv(s.ev));
            }
            updateEvReadout(s.ev);
            evSeekBar.setContentDescription(w.exposureLabel + " " + Strings.formatSignedEv(s.ev));

            // Film: Stock picker, group chips, stock chips
            boolean hasCatalog = catalog != null && !catalog.films.isEmpty();
            stockPickerButton.setEnabled(hasCatalog);
            if (film != null) {
                String label = film.fullDisplayName()
                        + (film.isoLabel().isEmpty() ? "" : (" · " + film.isoLabel()))
                        + (film.isMeasured() ? "" : (" · " + w.estimated));
                stockPickerButton.setText(label + "  ▾");
            } else {
                stockPickerButton.setText(w.loadingProfiles);
            }
            styleButton(stockPickerButton, p, false, false);
            rebuildGroupChips(w, p);
            rebuildStockChips(catalog, film, w, p);

            // Film: Development (show ONLY when > 1 development applies)
            if (film != null && film.developments.size() > 1) {
                developmentContainer.setVisibility(View.VISIBLE);
                rebuildDevelopmentChips(film, s.development, w, p);
            } else {
                developmentContainer.setVisibility(View.GONE);
            }

            boolean haloEnabled = hasCatalog && (idle || snap.busy == RenderController.BusyState.RENDERING_STATISTICAL) && !snap.locked;
            String value = Strings.formatGrain(s.halation) + "×";
            halationLabel.setText(w.halation());
            halationLabel.setTextColor(p.ink);
            halationHelp.setText(w.halationHelp());
            halationHelp.setTextColor(p.sub);
            halationValue.setEnabled(haloEnabled);
            halationValue.setText(value);
            halationValue.setContentDescription(w.halation() + " " + value + ". " + w.resetHalation());
            styleButton(halationValue, p, false, false);
            halationSlider.setEnabled(haloEnabled);
            halationSlider.setProgress((int) Math.round(s.halation * 10));
            if (Build.VERSION.SDK_INT >= 30) {
                halationSlider.setContentDescription(w.halation());
                halationSlider.setStateDescription(value);
            } else {
                halationSlider.setContentDescription(w.halation() + " " + value);
            }
            tintSeekBar(halationSlider, p, haloEnabled);
            creativeToggle.setText(w.creative());
            creativeToggle.setEnabled(haloEnabled);
            creativeToggle.setChecked(s.creative != null);
            creativeToggle.setTextColor(haloEnabled ? p.ink : p.sub);
            creativeToggle.setButtonTintList(ColorStateList.valueOf(haloEnabled ? p.ink : p.sub));
            creativeHelp.setText(w.creativeHelp());
            creativeHelp.setTextColor(p.sub);
            creativeControls.setVisibility(s.creative != null ? View.VISIBLE : View.GONE);
            if (s.creative != null) {
                strengthSlider.bind(s.creative, w, p, haloEnabled);
                spreadSlider.bind(s.creative, w, p, haloEnabled);
                value += " · " + w.creativeSummary(s.creative);
            }
            comparisonButton.setVisibility(snap.inputFile != null && !snap.batch ? View.VISIBLE : View.GONE);
            comparisonButton.setEnabled(haloEnabled && idle);
            comparisonButton.setText(w.comparisonAction(snap.comparing));
            styleButton(comparisonButton, p, false, false);
            String caption = w.comparisonLabel(value, snap.comparingBusy, snap.selected == null);
            comparisonCaption.setText(caption);
            comparisonCaption.setTextColor(p.sub);
            comparisonCaption.setVisibility(snap.comparing ? View.VISIBLE : View.GONE);
            comparisonView.setPalette(p);
            comparisonView.setRenderedImage(snap.selected, snap.stock, caption);
            comparisonView.setVisibility(snap.comparing && snap.selected != null ? View.VISIBLE : View.GONE);

            tintSeekBar(grainSeekBar, p, true);
            if (!draggingGrain) {
                grainSeekBar.setProgress(progressFromGrain(s.grain));
            }
            updateGrainReadout(s.grain);
            grainSeekBar.setContentDescription(w.grainLabel + " " + Strings.grainPercent(s.grain));

            for (WireModels.BlackMist level : WireModels.BlackMist.values()) {
                Button button = (Button) mistLevels.getChildAt(level.ordinal());
                boolean selected = level == s.blackMist;
                button.setSelected(selected);
                button.setTypeface(selected ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT);
                styleChip(button, p, selected, false);
            }

            // Print section: Show only what applies to the chosen film
            if (film == null) {
                printCard.setVisibility(View.GONE);
            } else if (film.reversal) {
                printCard.setVisibility(View.VISIBLE);
                slideNoteView.setVisibility(View.VISIBLE);
                printControlsContainer.setVisibility(View.GONE);
            } else {
                List<WireModels.PrintInfo> compatible = catalog.compatiblePrints(film);
                if (compatible.isEmpty()) {
                    printCard.setVisibility(View.GONE);
                } else {
                    printCard.setVisibility(View.VISIBLE);
                    slideNoteView.setVisibility(View.GONE);
                    printControlsContainer.setVisibility(View.VISIBLE);

                    WireModels.PrintInfo activePrint = catalog.findPrint(s.printId);
                    if (activePrint == null) {
                        activePrint = compatible.get(0);
                    }
                    String printText = activePrint.fullDisplayName()
                            + (activePrint.isMeasured() ? "" : (" · " + w.estimated));
                    printPickerButton.setText(printText + (compatible.size() > 1 ? "  ▾" : ""));
                    printPickerButton.setEnabled(compatible.size() > 1);
                    styleButton(printPickerButton, p, false, false);

                    if (activePrint.grades.size() > 1) {
                        gradeContainer.setVisibility(View.VISIBLE);
                        rebuildGradeChips(activePrint, s.grade, w, p);
                    } else {
                        gradeContainer.setVisibility(View.GONE);
                    }
                }
            }

            // Reset button enabled when catalog is ready
            resetButton.setEnabled(hasCatalog);
            styleButton(resetButton, p, false, false);
        } finally {
            bindingControls = false;
        }
    }

    private void rebuildGroupChips(Strings w, ThemePalette p) {
        groupChipsRow.removeAllViews();
        for (int i = 0; i < w.groups.length; i++) {
            final int groupIdx = i;
            Button chip = makeChipButton(w.groups[i], selectedGroup == groupIdx, p);
            chip.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    selectedGroup = groupIdx;
                    if (lastSnapshot != null) {
                        bindSnapshot(lastSnapshot);
                    }
                }
            });
            groupChipsRow.addView(chip);
        }
    }

    private void rebuildStockChips(
            WireModels.Catalog catalog,
            WireModels.FilmInfo activeFilm,
            Strings w,
            ThemePalette p
    ) {
        stockChipsRow.removeAllViews();
        if (catalog == null) {
            return;
        }
        for (int i = 0; i < catalog.films.size(); i++) {
            final WireModels.FilmInfo f = catalog.films.get(i);
            if (selectedGroup != WireModels.FilmInfo.GROUP_ALL && f.group() != selectedGroup) {
                continue;
            }
            boolean isSelected = activeFilm != null && activeFilm.id.equals(f.id);
            String label = f.cleanName();
            if (!f.isMeasured()) {
                label = label + " (" + w.estimated + ")";
            }
            Button chip = makeChipButton(label, isSelected, p);
            chip.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    selectFilm(f);
                }
            });
            stockChipsRow.addView(chip);
        }
    }

    private void rebuildDevelopmentChips(
            WireModels.FilmInfo film,
            int activeDev,
            Strings w,
            ThemePalette p
    ) {
        developmentChipsRow.removeAllViews();
        for (int i = 0; i < film.developments.size(); i++) {
            final int devIdx = i;
            String label = w.shortDevelopment(film.developments.get(i));
            Button chip = makeChipButton(label, activeDev == devIdx, p);
            chip.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    RenderSettings cur = controller.snapshot().settings;
                    controller.updateSettings(new RenderSettings(
                            cur.filmId, devIdx, cur.ev, cur.grain, cur.printId, cur.grade, cur.seed, cur.halation, cur.creative, cur.blackMist
                    ));
                }
            });
            developmentChipsRow.addView(chip);
        }
    }

    private void rebuildGradeChips(
            WireModels.PrintInfo print,
            int activeGrade,
            Strings w,
            ThemePalette p
    ) {
        gradeChipsRow.removeAllViews();
        List<Integer> order = print.sortedGradeIndices();
        for (int i = 0; i < order.size(); i++) {
            final int gradeIdx = order.get(i).intValue();
            String label = w.shortGrade(print.grades.get(gradeIdx));
            Button chip = makeChipButton(label, activeGrade == gradeIdx, p);
            chip.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    RenderSettings cur = controller.snapshot().settings;
                    controller.updateSettings(new RenderSettings(
                            cur.filmId, cur.development, cur.ev, cur.grain, cur.printId, gradeIdx, cur.seed, cur.halation, cur.creative, cur.blackMist
                    ));
                }
            });
            gradeChipsRow.addView(chip);
        }
    }

    private Button makeChipButton(String text, boolean selected, ThemePalette p) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setText(text);
        b.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        b.setTypeface(selected ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT);
        b.setMinHeight(UiStyle.dp(this, 44));
        b.setMinimumHeight(UiStyle.dp(this, 44));
        b.setMinWidth(UiStyle.dp(this, 48));
        b.setPadding(UiStyle.dp(this, 12), UiStyle.dp(this, 6), UiStyle.dp(this, 12), UiStyle.dp(this, 6));
        b.setFocusable(true);
        b.setSelected(selected);
        styleChip(b, p, selected, false);

        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.rightMargin = UiStyle.dp(this, 6);
        b.setLayoutParams(lp);
        return b;
    }

    private void styleChip(Button b, ThemePalette p, boolean selected, boolean accentBorder) {
        b.setBackground(UiStyle.chip(this, p, selected, accentBorder));
        b.setTextColor(selected ? p.keyInk : p.ink);
    }

    private void updateEvReadout(double ev) {
        ThemePalette p = pal();
        boolean moved = Math.abs(ev - WireModels.DEFAULT_EV) > 1e-4;
        evValueButton.setText(Strings.formatSignedEv(ev));
        evValueButton.setBackground(UiStyle.button(this, p, false, false));
        evValueButton.setTextColor(moved ? p.markInk : p.sub);
        evValueButton.setContentDescription(str().exposureLabel + " " + Strings.formatSignedEv(ev) + ". Reset to 0 EV");
    }

    private void updateGrainReadout(double grain) {
        ThemePalette p = pal();
        boolean moved = Math.abs(grain - WireModels.DEFAULT_GRAIN) > 1e-4;
        grainValueButton.setText(Strings.grainPercent(grain));
        grainValueButton.setBackground(UiStyle.button(this, p, false, false));
        grainValueButton.setTextColor(moved ? p.markInk : p.sub);
        grainValueButton.setContentDescription(str().grainLabel + " " + Strings.grainPercent(grain) + ". Reset to 100%");
    }

    private void selectFilm(WireModels.FilmInfo film) {
        RenderController.UiSnapshot snap = controller.snapshot();
        RenderSettings cur = snap.settings;
        String resolvedPrint = snap.catalog != null
                ? snap.catalog.resolvePrintForFilm(film, cur.printId)
                : film.defaultPrint;
        controller.updateSettings(new RenderSettings(
                film.id, 0, cur.ev, cur.grain, resolvedPrint, 0, cur.seed, cur.halation, cur.creative, cur.blackMist
        ));
    }

    private void applyEv(double ev) {
        RenderSettings cur = controller.snapshot().settings;
        controller.updateSettings(new RenderSettings(
                cur.filmId, cur.development, ev, cur.grain, cur.printId, cur.grade, cur.seed, cur.halation, cur.creative, cur.blackMist
        ));
    }

    private final class CreativeSlider {
        final boolean strength;
        final TextView label = makeControlLabel();
        final Button reset = makeActionButton();
        final SeekBar bar = new SeekBar(MainActivity.this);

        CreativeSlider(boolean strength) {
            this.strength = strength;
            LinearLayout header = new LinearLayout(MainActivity.this);
            header.setGravity(Gravity.CENTER_VERTICAL);
            header.addView(label, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1));
            header.addView(reset);
            creativeControls.addView(header);
            reset.setOnClickListener(v -> apply(strength
                    ? CreativeHalation.DEFAULT.strength : CreativeHalation.DEFAULT.spread));
            bar.setMinimumHeight(UiStyle.dp(MainActivity.this, 48));
            bar.setFocusable(true);
            bar.setMax(strength ? 100 : 20);
            bar.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
                @Override public void onProgressChanged(SeekBar seek, int step, boolean user) {
                    if (user && !bindingControls && seek.isEnabled())
                        apply(strength ? step : (20 + 5 * step) / 100.0);
                }
                @Override public void onStartTrackingTouch(SeekBar seek) {}
                @Override public void onStopTrackingTouch(SeekBar seek) {}
            });
            creativeControls.addView(bar);
        }

        void apply(double value) {
            RenderSettings s = controller.snapshot().settings;
            if (s.creative == null) return;
            controller.updateSettings(s.withCreative(strength
                    ? new CreativeHalation(value, s.creative.spread)
                    : new CreativeHalation(s.creative.strength, value)));
        }

        void bind(CreativeHalation effect, Strings w, ThemePalette p, boolean enabled) {
            String name = strength ? w.strength() : w.spread();
            String value = strength ? w.strengthValue(effect.strength) : w.spreadValue(effect.spread);
            String initial = strength ? w.strengthValue(CreativeHalation.DEFAULT.strength)
                    : w.spreadValue(CreativeHalation.DEFAULT.spread);
            label.setText(name);
            label.setTextColor(p.ink);
            reset.setEnabled(enabled);
            reset.setText(value);
            reset.setContentDescription(name + " " + value + ". " + w.resetCreative(initial));
            styleButton(reset, p, false, false);
            bar.setEnabled(enabled);
            bar.setProgress((int) Math.round(strength ? effect.strength : effect.spread * 20 - 4));
            String description = w.creative() + " · " + name;
            if (Build.VERSION.SDK_INT >= 30) bar.setStateDescription(value);
            else description += " " + value;
            bar.setContentDescription(description);
            tintSeekBar(bar, p, enabled);
        }
    }

    private void applyHalation(double value) {
        RenderSettings current = controller.snapshot().settings;
        controller.updateSettings(current.withHalation(value));
    }

    private void applyGrain(double grain) {
        RenderSettings cur = controller.snapshot().settings;
        controller.updateSettings(new RenderSettings(
                cur.filmId, cur.development, cur.ev, grain, cur.printId, cur.grade, cur.seed, cur.halation, cur.creative, cur.blackMist
        ));
    }

    private static double evFromProgress(int progress) {
        int clamped = Math.max(0, Math.min(EV_STEPS, progress));
        double ev = -3.0 + (clamped / 3.0);
        return Math.round(ev * 1000.0) / 1000.0;
    }

    private static int progressFromEv(double ev) {
        return (int) Math.max(0, Math.min(EV_STEPS, Math.round((ev + 3.0) * 3.0)));
    }

    private static double grainFromProgress(int progress) {
        int clamped = Math.max(0, Math.min(GRAIN_STEPS, progress));
        return clamped / 10.0;
    }

    private static int progressFromGrain(double grain) {
        return (int) Math.max(0, Math.min(GRAIN_STEPS, Math.round(grain * 10.0)));
    }

    private void reviewBatch() {
        RenderController.UiSnapshot snapshot = controller.snapshot();
        List<Integer> indices = new ArrayList<>();
        List<String> labels = new ArrayList<>();
        for (int i = 0; i < snapshot.items.size(); i++) {
            PhotoWorkflow.Item item = snapshot.items.get(i);
            if (item.output == null) continue;
            indices.add(i);
            labels.add((i + 1) + ". " + item.name);
        }
        new AlertDialog.Builder(this).setTitle(str().review())
                .setItems(labels.toArray(new String[0]), (dialog, which) ->
                        controller.review(snapshot.currentGeneration, indices.get(which)))
                .setNegativeButton(str().close, null).show();
    }

    private void confirmDiscard(Runnable action) {
        new AlertDialog.Builder(this).setMessage(str().discardQuestion())
                .setNegativeButton(str().cancel, null)
                .setPositiveButton(str().discard(), (dialog, which) -> action.run()).show();
    }

    private void requestProcess() {
        if (draggingEv || draggingGrain) return;
        RenderController.UiSnapshot snap = lastSnapshot;
        long id = snap.currentGeneration;
        if (snap.batch) {
            boolean retry = snap.request != null;
            new AlertDialog.Builder(this).setTitle(str().selection(snap.items.size()))
                    .setItems(new String[]{str().maximum(), str().smallerBatch()},
                            (d, which) -> controller.process(id, which == 1, retry))
                    .setNegativeButton(str().cancel, null).show();
        } else {
            controller.process(id, false, snap.batch && snap.request != null);
        }
    }

    private void launchOpenPhotoPicker() {
        if (!controller.canChoose()) return;
        new AlertDialog.Builder(this).setTitle(str().openPhoto)
                .setItems(new String[]{str().photoFormats(), str().allFiles()},
                        (dialog, which) -> openDocuments(which == 1))
                .setNegativeButton(str().cancel, null).show();
    }

    private void openDocuments(boolean allFiles) {
        if (!controller.canChoose()) return;
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        intent.setType("*/*");
        intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
        if (!allFiles) intent.putExtra(Intent.EXTRA_MIME_TYPES, InputMedia.pickerMimeTypes());
        try {
            startActivityForResult(intent, REQ_OPEN_PHOTO);
        } catch (RuntimeException e) {
            showSimpleDialog(str().openPhoto, str().errPickerUnavailable);
        }
    }

    private void launchSavePhotoPicker() {
        if (draggingEv || draggingGrain) return;
        RenderController.UiSnapshot snap = controller.snapshot();
        if (!snap.canSave) {
            if (snap.busy == RenderController.BusyState.IDLE)
                showSimpleDialog(str().savePhoto, str().noResultToSave);
            return;
        }
        if (snap.chooseSize) {
            Strings w = str();
            String full = snap.plan.dimensions(1) + " · " + w.maximum();
            String size = snap.plan.dimensions(snap.plan.exportSample(true));
            PhotoWorkflow.Item item = snap.items.get(0);
            if (item.status == PhotoWorkflow.Status.REDUCED) {
                size = item.result.width + " × " + item.result.height;
            }
            String smaller = size + " · " + w.smallerPhoto();
            new AlertDialog.Builder(this).setTitle(w.sizeChoice())
                    .setItems(new String[]{full, smaller}, (dialog, which) ->
                            controller.beginSavePicker(snap.currentGeneration, which == 1))
                    .setNegativeButton(w.cancel, null).show();
        } else {
            controller.beginSavePicker(snap.currentGeneration, false);
        }
    }

    private void showReadySavePicker() {
        RenderController.ExportTarget target = controller.takeReadyPicker();
        if (target == null) return;
        Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType(target.zip ? "application/zip" : "image/jpeg");
        intent.putExtra(Intent.EXTRA_TITLE, target.filename);
        pendingSaveGeneration = target.generation;
        try {
            startActivityForResult(intent, REQ_SAVE_PHOTO);
        } catch (RuntimeException e) {
            pendingSaveGeneration = RenderController.NO_GENERATION;
            controller.clearPendingSaveGeneration();
            showSimpleDialog(str().savePhoto, str().errPickerUnavailable);
        }
    }

    private void showFilmPickerDialog() {
        RenderController.UiSnapshot snap = controller.snapshot();
        if (snap.catalog == null || snap.catalog.films.isEmpty()) {
            return;
        }
        Strings w = str();
        final List<WireModels.FilmInfo> films = snap.catalog.films;
        String[] labels = new String[films.size()];
        int checked = 0;
        for (int i = 0; i < films.size(); i++) {
            WireModels.FilmInfo f = films.get(i);
            StringBuilder sb = new StringBuilder();
            sb.append(f.fullDisplayName());
            if (!f.isoLabel().isEmpty()) {
                sb.append(" · ").append(f.isoLabel());
            }
            sb.append(" (").append(f.process);
            if (!f.isMeasured()) {
                sb.append(", ").append(w.estimated);
            }
            sb.append(")");
            labels[i] = sb.toString();
            if (f.id.equals(snap.settings.filmId)) {
                checked = i;
            }
        }
        new AlertDialog.Builder(this)
                .setTitle(w.filmStockLabel)
                .setSingleChoiceItems(labels, checked, new DialogInterface.OnClickListener() {
                    @Override
                    public void onClick(DialogInterface dialog, int which) {
                        dialog.dismiss();
                        if (which >= 0 && which < films.size()) {
                            selectFilm(films.get(which));
                        }
                    }
                })
                .setNegativeButton(w.close, null)
                .show();
    }

    private void showPrintPickerDialog() {
        RenderController.UiSnapshot snap = controller.snapshot();
        if (snap.catalog == null) {
            return;
        }
        WireModels.FilmInfo film = snap.catalog.findFilm(snap.settings.filmId);
        if (film == null || film.reversal) {
            return;
        }
        final List<WireModels.PrintInfo> compatible = snap.catalog.compatiblePrints(film);
        if (compatible.isEmpty()) {
            return;
        }
        Strings w = str();
        String[] labels = new String[compatible.size()];
        int checked = 0;
        for (int i = 0; i < compatible.size(); i++) {
            WireModels.PrintInfo pr = compatible.get(i);
            labels[i] = pr.fullDisplayName() + (pr.isMeasured() ? "" : (" (" + w.estimated + ")"));
            if (pr.id.equals(snap.settings.printId)) {
                checked = i;
            }
        }
        new AlertDialog.Builder(this)
                .setTitle(w.printLabel)
                .setSingleChoiceItems(labels, checked, new DialogInterface.OnClickListener() {
                    @Override
                    public void onClick(DialogInterface dialog, int which) {
                        dialog.dismiss();
                        if (which >= 0 && which < compatible.size()) {
                            RenderSettings cur = controller.snapshot().settings;
                            controller.updateSettings(new RenderSettings(
                                    cur.filmId,
                                    cur.development,
                                    cur.ev,
                                    cur.grain,
                                    compatible.get(which).id,
                                    0,
                                    cur.seed, cur.halation, cur.creative, cur.blackMist
                            ));
                        }
                    }
                })
                .setNegativeButton(w.close, null)
                .show();
    }

    private void showAboutSourcesDialog() {
        Strings w = str();
        ThemePalette p = pal();
        RenderController.UiSnapshot snap = controller.snapshot();
        StringBuilder sb = new StringBuilder();
        sb.append(w.aboutOfflineNote).append("\n\n");

        if (snap.catalog != null) {
            WireModels.FilmInfo film = snap.catalog.findFilm(snap.settings.filmId);
            if (film != null) {
                sb.append("=== ").append(w.aboutFilmSources).append(" ===\n");
                sb.append(film.fullDisplayName())
                        .append(" (").append(film.process).append(", ")
                        .append(film.isMeasured() ? w.measured : w.estimated).append(")\n");
                appendSourcesMap(sb, film.sources);
                sb.append("\n");
            }
            if (snap.settings.printId != null) {
                WireModels.PrintInfo pr = snap.catalog.findPrint(snap.settings.printId);
                if (pr != null) {
                    sb.append("=== ").append(w.aboutPrintSources).append(" ===\n");
                    sb.append(pr.fullDisplayName())
                            .append(" (").append(pr.isMeasured() ? w.measured : w.estimated).append(")\n");
                    appendSourcesMap(sb, pr.sources);
                    sb.append("\n");
                }
            }
        }

        if (snap.assets != null) {
            appendDocFile(sb, w.aboutLicensesTitle, snap.assets.licensesFile);
            appendDocFile(sb, w.aboutChangelogTitle, snap.assets.changelogFile);
            appendDocFile(sb, w.aboutSpektrafilmTitle, snap.assets.spektrafilmLicenseFile);
        }

        ScrollView sv = new ScrollView(this);
        int pad = UiStyle.dp(this, 16);
        TextView tv = new TextView(this);
        tv.setPadding(pad, pad, pad, pad);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        tv.setTextColor(p.ink);
        tv.setBackgroundColor(p.lift);
        tv.setTextIsSelectable(true);
        tv.setText(sb.toString());
        sv.addView(tv);

        new AlertDialog.Builder(this)
                .setTitle(w.aboutTitle)
                .setView(sv)
                .setPositiveButton(w.close, null)
                .show();
    }

    private static void appendSourcesMap(StringBuilder sb, Map<String, String> sources) {
        if (sources == null || sources.isEmpty()) {
            return;
        }
        for (Map.Entry<String, String> e : sources.entrySet()) {
            sb.append("• ").append(e.getKey()).append(": ").append(e.getValue()).append("\n");
        }
    }

    private static void appendDocFile(StringBuilder sb, String title, File file) {
        if (file == null || !file.isFile()) {
            return;
        }
        try {
            String text = ProfileAssets.readUtf8File(file).trim();
            if (!text.isEmpty()) {
                sb.append("=== ").append(title).append(" ===\n");
                sb.append(text).append("\n\n");
            }
        } catch (IOException ignored) {
        }
    }

    private void showSimpleDialog(String title, String message) {
        new AlertDialog.Builder(this)
                .setTitle(title)
                .setMessage(message)
                .setPositiveButton(str().close, null)
                .show();
    }

    private static String formatErrorMessage(RenderController.ErrorState err, Strings w) {
        switch (err.category) {
            case INPUT_RAW_UNSUPPORTED:
                return w.errRawNotSupported;
            case INPUT_FORMAT_UNSUPPORTED:
                return w.errFormatNotSupported;
            case INPUT_TOO_LARGE:
                return w.errFileTooLarge + formatDetailSuffix(err);
            case CACHE_LOST:
                return w.cacheLost();
            case INPUT_IO:
                return w.errReadFailed + formatDetailSuffix(err);
            case ASSETS_OR_CATALOG:
                return w.errNoProfiles + formatDetailSuffix(err);
            case SAVE_FAILED:
                return w.saveFailed + formatDetailSuffix(err);
            case RENDER_FAILED:
            default:
                if ("decode_failed".equals(err.code)) {
                    return w.errDecodeOutput;
                }
                return (err.detail != null && !err.detail.isEmpty())
                        ? (err.code != null && !err.code.isEmpty() ? ("[" + err.code + "] " + err.detail) : err.detail)
                        : w.errReadFailed;
        }
    }

    private static String formatDetailSuffix(RenderController.ErrorState err) {
        if (err.detail == null || err.detail.isEmpty()) {
            return "";
        }
        return "\n(" + err.detail + ")";
    }
}
