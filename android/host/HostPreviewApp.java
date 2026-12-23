import org.silverfox.mobile.InputMedia;
import org.silverfox.mobile.Native;
import org.silverfox.mobile.Strings;
import org.silverfox.mobile.ThemePalette;
import org.silverfox.mobile.WireModels;

import java.awt.BorderLayout;
import java.awt.Color;
import java.awt.Dimension;
import java.awt.FlowLayout;
import java.awt.Graphics;
import java.awt.Graphics2D;
import java.awt.RenderingHints;
import java.awt.event.ActionEvent;
import java.awt.event.ActionListener;
import java.awt.event.WindowAdapter;
import java.awt.event.WindowEvent;
import java.awt.image.BufferedImage;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicLong;
import java.util.concurrent.atomic.AtomicReference;
import javax.imageio.ImageIO;
import javax.swing.BorderFactory;
import javax.swing.Box;
import javax.swing.BoxLayout;
import javax.swing.DefaultComboBoxModel;
import javax.swing.JButton;
import javax.swing.JComboBox;
import javax.swing.JFileChooser;
import javax.swing.JFrame;
import javax.swing.JLabel;
import javax.swing.JOptionPane;
import javax.swing.JPanel;
import javax.swing.JScrollPane;
import javax.swing.JSlider;
import javax.swing.JTextArea;
import javax.swing.SwingUtilities;
import javax.swing.event.ChangeEvent;
import javax.swing.event.ChangeListener;
import javax.swing.filechooser.FileNameExtensionFilter;

/**
 * Host JVM Swing fallback UI driving the exact same production {@link Native} JNI bridge,
 * wire models, bounded input staging, English copy, and light/dark palettes as Android.
 *
 * <p>Compile and run with JDK 17 (Java 8 bytecode) and {@code -Djava.library.path=<dir>} pointing
 * to the host-built {@code libsilverfox_mobile.so}:
 * <pre>
 *   javac -source 8 -target 8 -d out \
 *     android/src/org/silverfox/mobile/Native.java \
 *     android/src/org/silverfox/mobile/Json.java \
 *     android/src/org/silverfox/mobile/WireModels.java \
 *     android/src/org/silverfox/mobile/RenderSettings.java \
 *     android/src/org/silverfox/mobile/PhotoWorkflow.java \
 *     android/src/org/silverfox/mobile/Strings.java \
 *     android/src/org/silverfox/mobile/ThemePalette.java \
 *     android/src/org/silverfox/mobile/InputMedia.java \
 *     android/host/HostPreviewApp.java
 *   java -Djava.library.path=target/release -cp out HostPreviewApp [profilesDir]
 * </pre>
 */
public final class HostPreviewApp extends JFrame {
    private static final int EV_MIN = -9;   // -3.0 EV in 1/3 stops
    private static final int EV_MAX = 9;    // +3.0 EV
    private static final int GRAIN_MIN = 0; // 0.0
    private static final int GRAIN_MAX = 20; // 2.0 in 0.1 steps

    private final File profilesDir;
    private final File workDir;
    private final ExecutorService executor;
    private final AtomicLong activeGeneration = new AtomicLong(0L);
    private final AtomicReference<RenderJob> pendingJob = new AtomicReference<RenderJob>();

    private boolean darkTheme = false;
    private boolean binding = false;

    private WireModels.Catalog catalog;
    private File stagedInputFile;
    private String sourceDisplayName;
    private File lastOutputFile;
    private WireModels.RenderResult lastResult;
    private long lastOutputGeneration;

    private String filmId = WireModels.DEFAULT_FILM_ID;
    private int development = 0;
    private double ev = WireModels.DEFAULT_EV;
    private double grain = WireModels.DEFAULT_GRAIN;
    private String printId = null;
    private int grade = 0;
    private int seed = WireModels.DEFAULT_SEED;

    // UI widgets
    private JPanel rootPanel;
    private JPanel headerPanel;
    private JPanel controlsPanel;
    private PreviewCanvas previewCanvas;
    private JButton openBtn;
    private JButton saveBtn;
    private JButton aboutBtn;
    private JButton themeBtn;
    private JButton cancelBtn;
    private JButton retryBtn;
    private JButton resetBtn;
    private JButton nextSeedBtn;

    private JLabel statusLabel;
    private JLabel metaLabel;
    private JLabel previewHelpLabel;
    private JLabel evLabel;
    private JLabel evValueLabel;
    private JSlider evSlider;
    private JLabel stockLabel;
    private JComboBox<String> stockCombo;
    private JLabel devLabel;
    private JComboBox<String> devCombo;
    private JLabel grainLabel;
    private JLabel grainValueLabel;
    private JSlider grainSlider;
    private JLabel seedLabel;
    private JLabel printLabel;
    private JComboBox<String> printCombo;
    private JLabel gradeLabel;
    private JComboBox<String> gradeCombo;
    private JLabel slideNote;

    private List<WireModels.PrintInfo> currentCompatiblePrints;
    private List<Integer> currentGradeOrder;
    private Runnable lastFailedAction;

    private static final class RenderJob {
        final long generation;
        final File inputFile;
        final WireModels.RenderRequest request;

        RenderJob(long generation, File inputFile, WireModels.RenderRequest request) {
            this.generation = generation;
            this.inputFile = inputFile;
            this.request = request;
        }
    }

    public static void main(String[] args) throws Exception {
        final File profilesDir = resolveProfilesDir(args);
        SwingUtilities.invokeLater(new Runnable() {
            @Override
            public void run() {
                try {
                    HostPreviewApp app = new HostPreviewApp(profilesDir);
                    app.setVisible(true);
                } catch (IOException e) {
                    JOptionPane.showMessageDialog(null, "Failed to start Silverfox host UI: " + e.getMessage());
                }
            }
        });
    }

    private HostPreviewApp(File profilesDir) throws IOException {
        super("Silverfox");
        this.profilesDir = profilesDir;
        this.workDir = Files.createTempDirectory("silverfox-host-ui-").toFile();
        this.executor = Executors.newSingleThreadExecutor();

        setDefaultCloseOperation(JFrame.DISPOSE_ON_CLOSE);
        setMinimumSize(new Dimension(960, 640));
        setSize(1120, 740);
        setLocationRelativeTo(null);

        addWindowListener(new WindowAdapter() {
            @Override
            public void windowClosed(WindowEvent e) {
                activeGeneration.incrementAndGet();
                executor.shutdownNow();
                deleteRecursively(workDir);
            }
        });

        buildUi();
        applyPaletteAndCopy();
        loadCatalogAsync();
    }

    private Strings str() {
        return Strings.EN;
    }

    private ThemePalette pal() {
        return ThemePalette.of(darkTheme);
    }

    private void buildUi() {
        rootPanel = new JPanel(new BorderLayout(12, 12));
        rootPanel.setBorder(BorderFactory.createEmptyBorder(12, 12, 12, 12));

        headerPanel = new JPanel(new FlowLayout(FlowLayout.LEFT, 8, 6));
        openBtn = new JButton();
        openBtn.addActionListener(new ActionListener() {
            @Override
            public void actionPerformed(ActionEvent e) {
                choosePhoto();
            }
        });
        saveBtn = new JButton();
        saveBtn.setEnabled(false);
        saveBtn.addActionListener(new ActionListener() {
            @Override
            public void actionPerformed(ActionEvent e) {
                savePhoto();
            }
        });
        aboutBtn = new JButton();
        aboutBtn.addActionListener(new ActionListener() {
            @Override
            public void actionPerformed(ActionEvent e) {
                showAboutDialog();
            }
        });
        themeBtn = new JButton();
        themeBtn.addActionListener(new ActionListener() {
            @Override
            public void actionPerformed(ActionEvent e) {
                darkTheme = !darkTheme;
                applyPaletteAndCopy();
            }
        });

        headerPanel.add(openBtn);
        headerPanel.add(saveBtn);
        headerPanel.add(aboutBtn);
        headerPanel.add(themeBtn);
        rootPanel.add(headerPanel, BorderLayout.NORTH);

        // Center preview column
        JPanel previewArea = new JPanel(new BorderLayout(8, 8));
        previewArea.setOpaque(false);

        previewHelpLabel = new JLabel();
        previewArea.add(previewHelpLabel, BorderLayout.NORTH);

        previewCanvas = new PreviewCanvas();
        previewArea.add(previewCanvas, BorderLayout.CENTER);

        JPanel bottomStatus = new JPanel(new BorderLayout(8, 4));
        bottomStatus.setOpaque(false);
        metaLabel = new JLabel(" ");
        statusLabel = new JLabel(" ");
        JPanel statusButtons = new JPanel(new FlowLayout(FlowLayout.RIGHT, 6, 0));
        statusButtons.setOpaque(false);
        cancelBtn = new JButton();
        cancelBtn.setVisible(false);
        cancelBtn.addActionListener(new ActionListener() {
            @Override
            public void actionPerformed(ActionEvent e) {
                cancelRender();
            }
        });
        retryBtn = new JButton();
        retryBtn.setVisible(false);
        retryBtn.addActionListener(new ActionListener() {
            @Override
            public void actionPerformed(ActionEvent e) {
                if (lastFailedAction != null) {
                    lastFailedAction.run();
                }
            }
        });
        statusButtons.add(cancelBtn);
        statusButtons.add(retryBtn);

        JPanel labels = new JPanel();
        labels.setOpaque(false);
        labels.setLayout(new BoxLayout(labels, BoxLayout.Y_AXIS));
        labels.add(metaLabel);
        labels.add(statusLabel);
        bottomStatus.add(labels, BorderLayout.CENTER);
        bottomStatus.add(statusButtons, BorderLayout.EAST);
        previewArea.add(bottomStatus, BorderLayout.SOUTH);

        rootPanel.add(previewArea, BorderLayout.CENTER);

        // Right controls panel (Camera -> Film -> Print)
        controlsPanel = new JPanel();
        controlsPanel.setLayout(new BoxLayout(controlsPanel, BoxLayout.Y_AXIS));
        controlsPanel.setBorder(BorderFactory.createEmptyBorder(12, 12, 12, 12));

        evLabel = new JLabel();
        evValueLabel = new JLabel("0.0 EV");
        evSlider = new JSlider(EV_MIN, EV_MAX, 0);
        evSlider.addChangeListener(new ChangeListener() {
            @Override
            public void stateChanged(ChangeEvent e) {
                if (binding) {
                    return;
                }
                ev = Math.round((evSlider.getValue() / 3.0) * 1000.0) / 1000.0;
                evValueLabel.setText(Strings.formatSignedEv(ev));
                if (!evSlider.getValueIsAdjusting()) {
                    enqueueRender();
                }
            }
        });

        stockLabel = new JLabel();
        stockCombo = new JComboBox<String>();
        stockCombo.setMaximumSize(new Dimension(Integer.MAX_VALUE, 32));
        stockCombo.addActionListener(new ActionListener() {
            @Override
            public void actionPerformed(ActionEvent e) {
                if (binding || catalog == null) {
                    return;
                }
                int idx = stockCombo.getSelectedIndex();
                if (idx >= 0 && idx < catalog.films.size()) {
                    WireModels.FilmInfo chosen = catalog.films.get(idx);
                    filmId = chosen.id;
                    development = 0;
                    printId = catalog.resolvePrintForFilm(chosen, printId);
                    grade = 0;
                    refreshControls();
                    enqueueRender();
                }
            }
        });

        devLabel = new JLabel();
        devCombo = new JComboBox<String>();
        devCombo.setMaximumSize(new Dimension(Integer.MAX_VALUE, 32));
        devCombo.addActionListener(new ActionListener() {
            @Override
            public void actionPerformed(ActionEvent e) {
                if (binding) {
                    return;
                }
                int idx = devCombo.getSelectedIndex();
                if (idx >= 0) {
                    development = idx;
                    enqueueRender();
                }
            }
        });

        grainLabel = new JLabel();
        grainValueLabel = new JLabel("1.0");
        grainSlider = new JSlider(GRAIN_MIN, GRAIN_MAX, 10);
        grainSlider.addChangeListener(new ChangeListener() {
            @Override
            public void stateChanged(ChangeEvent e) {
                if (binding || !grainSlider.isEnabled()) {
                    return;
                }
                grain = Math.round((grainSlider.getValue() * 0.1) * 10.0) / 10.0;
                grainValueLabel.setText(Strings.formatGrain(grain));
                if (!grainSlider.getValueIsAdjusting()) {
                    enqueueRender();
                }
            }
        });

        seedLabel = new JLabel();
        nextSeedBtn = new JButton();
        nextSeedBtn.addActionListener(new ActionListener() {
            @Override
            public void actionPerformed(ActionEvent e) {
                seed = (seed >= Integer.MAX_VALUE) ? 1 : (seed + 1);
                refreshControls();
                enqueueRender();
            }
        });

        printLabel = new JLabel();
        printCombo = new JComboBox<String>();
        printCombo.setMaximumSize(new Dimension(Integer.MAX_VALUE, 32));
        printCombo.addActionListener(new ActionListener() {
            @Override
            public void actionPerformed(ActionEvent e) {
                if (binding || currentCompatiblePrints == null) {
                    return;
                }
                int idx = printCombo.getSelectedIndex();
                if (idx >= 0 && idx < currentCompatiblePrints.size()) {
                    printId = currentCompatiblePrints.get(idx).id;
                    grade = 0;
                    refreshControls();
                    enqueueRender();
                }
            }
        });

        gradeLabel = new JLabel();
        gradeCombo = new JComboBox<String>();
        gradeCombo.setMaximumSize(new Dimension(Integer.MAX_VALUE, 32));
        gradeCombo.addActionListener(new ActionListener() {
            @Override
            public void actionPerformed(ActionEvent e) {
                if (binding || currentGradeOrder == null) {
                    return;
                }
                int idx = gradeCombo.getSelectedIndex();
                if (idx >= 0 && idx < currentGradeOrder.size()) {
                    grade = currentGradeOrder.get(idx).intValue();
                    enqueueRender();
                }
            }
        });
        slideNote = new JLabel();
        slideNote.setVisible(false);

        resetBtn = new JButton();
        resetBtn.addActionListener(new ActionListener() {
            @Override
            public void actionPerformed(ActionEvent e) {
                ev = WireModels.DEFAULT_EV;
                development = 0;
                grain = WireModels.DEFAULT_GRAIN;
                seed = WireModels.DEFAULT_SEED;
                grade = 0;
                if (catalog != null) {
                    WireModels.FilmInfo f = catalog.findFilm(filmId);
                    if (f != null) {
                        printId = catalog.resolvePrintForFilm(f, f.defaultPrint);
                    }
                }
                refreshControls();
                enqueueRender();
            }
        });

        addLeft(controlsPanel, evLabel);
        addLeft(controlsPanel, evValueLabel);
        addLeft(controlsPanel, evSlider);
        controlsPanel.add(Box.createVerticalStrut(12));
        addLeft(controlsPanel, stockLabel);
        addLeft(controlsPanel, stockCombo);
        controlsPanel.add(Box.createVerticalStrut(8));
        addLeft(controlsPanel, devLabel);
        addLeft(controlsPanel, devCombo);
        controlsPanel.add(Box.createVerticalStrut(10));
        addLeft(controlsPanel, grainLabel);
        addLeft(controlsPanel, grainValueLabel);
        addLeft(controlsPanel, grainSlider);
        controlsPanel.add(Box.createVerticalStrut(10));
        addLeft(controlsPanel, seedLabel);
        addLeft(controlsPanel, nextSeedBtn);
        controlsPanel.add(Box.createVerticalStrut(14));
        addLeft(controlsPanel, slideNote);
        addLeft(controlsPanel, printLabel);
        addLeft(controlsPanel, printCombo);
        controlsPanel.add(Box.createVerticalStrut(8));
        addLeft(controlsPanel, gradeLabel);
        addLeft(controlsPanel, gradeCombo);
        controlsPanel.add(Box.createVerticalStrut(16));
        addLeft(controlsPanel, resetBtn);

        JScrollPane ctrlScroll = new JScrollPane(controlsPanel);
        ctrlScroll.setPreferredSize(new Dimension(340, 600));
        ctrlScroll.setBorder(BorderFactory.createEmptyBorder());
        rootPanel.add(ctrlScroll, BorderLayout.EAST);

        setContentPane(rootPanel);
    }

    private static void addLeft(JPanel parent, java.awt.Component c) {
        if (c instanceof javax.swing.JComponent) {
            ((javax.swing.JComponent) c).setAlignmentX(LEFT_ALIGNMENT);
        }
        parent.add(c);
    }

    private void applyPaletteAndCopy() {
        ThemePalette p = pal();
        Strings w = str();
        Color body = argb(p.body);
        Color lift = argb(p.lift);
        Color ink = argb(p.ink);
        Color sub = argb(p.sub);

        rootPanel.setBackground(body);
        headerPanel.setBackground(lift);
        controlsPanel.setBackground(lift);
        previewCanvas.setPalette(p);

        openBtn.setText(w.openPhoto);
        saveBtn.setText(w.savePhoto);
        aboutBtn.setText(w.aboutSources);
        themeBtn.setText(darkTheme ? w.lightMode : w.darkMode);
        previewHelpLabel.setText("Develop preview · up to 1024 px on the long side");
        cancelBtn.setText(w.cancel);
        retryBtn.setText(w.retry);
        resetBtn.setText(w.resetRealFilm);
        nextSeedBtn.setText(w.nextSeed);

        evLabel.setText(w.sectionCamera + " · " + w.exposureLabel);
        stockLabel.setText(w.sectionFilm + " · " + w.filmStockLabel);
        devLabel.setText(w.developmentLabel);
        grainLabel.setText(w.grainLabel);
        printLabel.setText(w.sectionPrint + " · " + w.printLabel);
        gradeLabel.setText(w.gradeLabel);
        slideNote.setText("<html><body style='width:260px'>" + w.slideNoPrint + "</body></html>");

        JLabel[] inkLabels = new JLabel[]{evLabel, stockLabel, devLabel, grainLabel, seedLabel, printLabel, gradeLabel, statusLabel};
        for (int i = 0; i < inkLabels.length; i++) {
            inkLabels[i].setForeground(ink);
        }
        JLabel[] subLabels = new JLabel[]{evValueLabel, grainValueLabel, previewHelpLabel, metaLabel, slideNote};
        for (int i = 0; i < subLabels.length; i++) {
            subLabels[i].setForeground(sub);
        }
        evSlider.setBackground(lift);
        grainSlider.setBackground(lift);
    }

    private void loadCatalogAsync() {
        statusLabel.setText(str().loadingProfiles);
        retryBtn.setVisible(false);
        executor.submit(new Runnable() {
            @Override
            public void run() {
                try {
                    String raw = Native.catalog(profilesDir.getAbsolutePath());
                    final WireModels.Catalog parsed = WireModels.Catalog.parseResponse(raw);
                    SwingUtilities.invokeLater(new Runnable() {
                        @Override
                        public void run() {
                            catalog = parsed;
                            WireModels.FilmInfo def = parsed.defaultFilm();
                            if (def != null) {
                                filmId = def.id;
                                printId = parsed.resolvePrintForFilm(def, def.defaultPrint);
                            }
                            statusLabel.setText(" ");
                            refreshControls();
                        }
                    });
                } catch (final Throwable t) {
                    SwingUtilities.invokeLater(new Runnable() {
                        @Override
                        public void run() {
                            lastFailedAction = new Runnable() {
                                @Override
                                public void run() {
                                    loadCatalogAsync();
                                }
                            };
                            statusLabel.setText(str().errNoProfiles + " (" + t.getMessage() + ")");
                            retryBtn.setVisible(true);
                        }
                    });
                }
            }
        });
    }

    private void refreshControls() {
        binding = true;
        try {
            Strings w = str();

            evSlider.setValue((int) Math.round(ev * 3.0));
            evValueLabel.setText(Strings.formatSignedEv(ev));

            grainSlider.setValue((int) Math.round(grain * 10.0));
            grainValueLabel.setText(Strings.formatGrain(grain));
            seedLabel.setText(w.seedLabel + ": #" + seed);

            if (catalog == null) {
                return;
            }
            DefaultComboBoxModel<String> filmModel = new DefaultComboBoxModel<String>();
            int filmSel = 0;
            for (int i = 0; i < catalog.films.size(); i++) {
                WireModels.FilmInfo f = catalog.films.get(i);
                filmModel.addElement(f.fullDisplayName() + (f.isMeasured() ? "" : (" (" + w.estimated + ")")));
                if (f.id.equals(filmId)) {
                    filmSel = i;
                }
            }
            stockCombo.setModel(filmModel);
            stockCombo.setSelectedIndex(filmSel);

            WireModels.FilmInfo activeFilm = catalog.findFilm(filmId);
            if (activeFilm != null && activeFilm.developments.size() > 1) {
                devLabel.setVisible(true);
                devCombo.setVisible(true);
                DefaultComboBoxModel<String> devModel = new DefaultComboBoxModel<String>();
                for (int i = 0; i < activeFilm.developments.size(); i++) {
                    devModel.addElement(w.shortDevelopment(activeFilm.developments.get(i)));
                }
                devCombo.setModel(devModel);
                devCombo.setSelectedIndex(Math.min(development, activeFilm.developments.size() - 1));
            } else {
                devLabel.setVisible(false);
                devCombo.setVisible(false);
            }

            if (activeFilm == null || activeFilm.reversal) {
                slideNote.setVisible(activeFilm != null && activeFilm.reversal);
                printLabel.setVisible(false);
                printCombo.setVisible(false);
                gradeLabel.setVisible(false);
                gradeCombo.setVisible(false);
            } else {
                slideNote.setVisible(false);
                currentCompatiblePrints = catalog.compatiblePrints(activeFilm);
                printId = catalog.resolvePrintForFilm(activeFilm, printId);
                printLabel.setVisible(!currentCompatiblePrints.isEmpty());
                printCombo.setVisible(!currentCompatiblePrints.isEmpty());

                DefaultComboBoxModel<String> prModel = new DefaultComboBoxModel<String>();
                int prSel = 0;
                for (int i = 0; i < currentCompatiblePrints.size(); i++) {
                    WireModels.PrintInfo pr = currentCompatiblePrints.get(i);
                    prModel.addElement(pr.fullDisplayName() + (pr.isMeasured() ? "" : (" (" + w.estimated + ")")));
                    if (pr.id.equals(printId)) {
                        prSel = i;
                    }
                }
                printCombo.setModel(prModel);
                if (!currentCompatiblePrints.isEmpty()) {
                    printCombo.setSelectedIndex(prSel);
                }

                WireModels.PrintInfo activePrint = catalog.findPrint(printId);
                if (activePrint != null && activePrint.grades.size() > 1) {
                    gradeLabel.setVisible(true);
                    gradeCombo.setVisible(true);
                    currentGradeOrder = activePrint.sortedGradeIndices();
                    DefaultComboBoxModel<String> gModel = new DefaultComboBoxModel<String>();
                    int gSel = 0;
                    for (int i = 0; i < currentGradeOrder.size(); i++) {
                        int gIdx = currentGradeOrder.get(i).intValue();
                        gModel.addElement(w.shortGrade(activePrint.grades.get(gIdx)));
                        if (gIdx == grade) {
                            gSel = i;
                        }
                    }
                    gradeCombo.setModel(gModel);
                    gradeCombo.setSelectedIndex(gSel);
                } else {
                    gradeLabel.setVisible(false);
                    gradeCombo.setVisible(false);
                }
            }
        } finally {
            binding = false;
        }
    }

    private void choosePhoto() {
        JFileChooser fc = new JFileChooser();
        fc.setFileFilter(new FileNameExtensionFilter(str().photoFormats(), "jpg", "jpeg", "png", "dng", "arw", "nef", "pef"));
        if (fc.showOpenDialog(this) != JFileChooser.APPROVE_OPTION) {
            return;
        }
        final File chosen = fc.getSelectedFile();
        if (chosen == null) {
            return;
        }
        activeGeneration.incrementAndGet();
        saveBtn.setEnabled(false);
        statusLabel.setText(str().loadingPhoto);
        retryBtn.setVisible(false);
        executor.submit(new Runnable() {
            @Override
            public void run() {
                try {
                    FileInputStream in = new FileInputStream(chosen);
                    final InputMedia.StagedInput staged;
                    try {
                        staged = InputMedia.stageToPrivateCache(in, workDir, chosen.getName(), null, chosen.length());
                    } finally {
                        in.close();
                    }
                    SwingUtilities.invokeLater(new Runnable() {
                        @Override
                        public void run() {
                            if (stagedInputFile != null && !stagedInputFile.equals(staged.file)) {
                                //noinspection ResultOfMethodCallIgnored
                                stagedInputFile.delete();
                            }
                            stagedInputFile = staged.file;
                            sourceDisplayName = staged.displayName;
                            statusLabel.setText(" ");
                            enqueueRender();
                        }
                    });
                } catch (final InputMedia.MediaException e) {
                    SwingUtilities.invokeLater(new Runnable() {
                        @Override
                        public void run() {
                            Strings w = str();
                            if (e.kind == InputMedia.ErrorKind.RAW_NOT_SUPPORTED) {
                                statusLabel.setText(w.errRawNotSupported);
                            } else if (e.kind == InputMedia.ErrorKind.TOO_LARGE) {
                                statusLabel.setText(w.errFileTooLarge);
                            } else if (e.kind == InputMedia.ErrorKind.FORMAT_NOT_SUPPORTED) {
                                statusLabel.setText(w.errFormatNotSupported);
                            } else {
                                statusLabel.setText(w.errReadFailed + ": " + e.getMessage());
                            }
                        }
                    });
                } catch (final Throwable t) {
                    SwingUtilities.invokeLater(new Runnable() {
                        @Override
                        public void run() {
                            statusLabel.setText(str().errReadFailed + ": " + t.getMessage());
                        }
                    });
                }
            }
        });
    }

    private void enqueueRender() {
        if (catalog == null || stagedInputFile == null || !stagedInputFile.isFile()) {
            return;
        }
        long gen = activeGeneration.incrementAndGet();
        saveBtn.setEnabled(false);
        WireModels.RenderRequest req = new WireModels.RenderRequest(WireModels.MODE_STATISTICAL, filmId, development, ev, grain, printId, grade, seed);
        pendingJob.set(new RenderJob(gen, stagedInputFile, req));
        statusLabel.setText(str().developingStatistical);
        cancelBtn.setVisible(true);
        retryBtn.setVisible(false);

        executor.submit(new Runnable() {
            @Override
            public void run() {
                RenderJob job = pendingJob.getAndSet(null);
                if (job == null || job.generation != activeGeneration.get()) {
                    return;
                }
                final File outFile = new File(workDir, "render-" + job.generation + "-" + UUID.randomUUID() + ".jpg");
                try {
                    String raw = Native.render(
                            profilesDir.getAbsolutePath(),
                            job.inputFile.getAbsolutePath(),
                            outFile.getAbsolutePath(),
                            job.request.toJson()
                    );
                    if (job.generation != activeGeneration.get()) {
                        //noinspection ResultOfMethodCallIgnored
                        outFile.delete();
                        return;
                    }
                    final WireModels.RenderResult result = WireModels.RenderResult.parseResponse(raw);
                    final BufferedImage img = ImageIO.read(outFile);
                    if (img == null) {
                        throw new IOException("Could not decode rendered output");
                    }
                    SwingUtilities.invokeLater(new Runnable() {
                        @Override
                        public void run() {
                            if (job.generation != activeGeneration.get()) {
                                //noinspection ResultOfMethodCallIgnored
                                outFile.delete();
                                return;
                            }
                            if (lastOutputFile != null && !lastOutputFile.equals(outFile)) {
                                //noinspection ResultOfMethodCallIgnored
                                lastOutputFile.delete();
                            }
                            lastOutputFile = outFile;
                            lastResult = result;
                            lastOutputGeneration = job.generation;
                            saveBtn.setEnabled(true);
                            cancelBtn.setVisible(false);
                            retryBtn.setVisible(false);
                            statusLabel.setText(" ");
                            previewCanvas.setImage(img);
                            metaLabel.setText(str().formatRenderSummary(result, catalog));
                        }
                    });
                } catch (final Throwable t) {
                    //noinspection ResultOfMethodCallIgnored
                    outFile.delete();
                    SwingUtilities.invokeLater(new Runnable() {
                        @Override
                        public void run() {
                            if (job.generation != activeGeneration.get()) {
                                return;
                            }
                            cancelBtn.setVisible(false);
                            lastFailedAction = new Runnable() {
                                @Override
                                public void run() {
                                    enqueueRender();
                                }
                            };
                            statusLabel.setText(t.getMessage());
                            retryBtn.setVisible(true);
                        }
                    });
                }
            }
        });
    }

    private void cancelRender() {
        activeGeneration.incrementAndGet();
        pendingJob.set(null);
        saveBtn.setEnabled(false);
        cancelBtn.setVisible(false);
        statusLabel.setText(str().renderCancelled);
    }

    private void savePhoto() {
        if (lastOutputFile == null || !lastOutputFile.isFile() || lastResult == null
                || lastOutputGeneration != activeGeneration.get()) {
            return;
        }
        final long exportGeneration = lastOutputGeneration;
        final File src = lastOutputFile;
        JFileChooser fc = new JFileChooser();
        fc.setSelectedFile(new File(InputMedia.suggestedExportFilename(
                sourceDisplayName, lastResult.film)));
        if (fc.showSaveDialog(this) != JFileChooser.APPROVE_OPTION) {
            return;
        }
        final File dst = fc.getSelectedFile();
        if (dst == null || exportGeneration != activeGeneration.get() || !src.isFile()) {
            return;
        }
        statusLabel.setText(str().savingPhoto);
        executor.submit(new Runnable() {
            @Override
            public void run() {
                try {
                    FileOutputStream out = new FileOutputStream(dst);
                    try {
                        InputMedia.copyFileToStream(src, out);
                    } finally {
                        out.close();
                    }
                    SwingUtilities.invokeLater(new Runnable() {
                        @Override
                        public void run() {
                            statusLabel.setText(str().savedPrefix + dst.getName());
                        }
                    });
                } catch (final IOException e) {
                    SwingUtilities.invokeLater(new Runnable() {
                        @Override
                        public void run() {
                            statusLabel.setText(str().saveFailed + ": " + e.getMessage());
                        }
                    });
                }
            }
        });
    }

    private void showAboutDialog() {
        Strings w = str();
        StringBuilder sb = new StringBuilder();
        sb.append(w.aboutOfflineNote).append("\n\n");
        if (catalog != null) {
            WireModels.FilmInfo f = catalog.findFilm(filmId);
            if (f != null) {
                sb.append("=== ").append(w.aboutFilmSources).append(" ===\n");
                sb.append(f.fullDisplayName()).append(" (").append(f.isMeasured() ? w.measured : w.estimated).append(")\n");
                for (Map.Entry<String, String> e : f.sources.entrySet()) {
                    sb.append("• ").append(e.getKey()).append(": ").append(e.getValue()).append("\n");
                }
                sb.append("\n");
            }
            WireModels.PrintInfo pr = catalog.findPrint(printId);
            if (pr != null) {
                sb.append("=== ").append(w.aboutPrintSources).append(" ===\n");
                sb.append(pr.fullDisplayName()).append(" (").append(pr.isMeasured() ? w.measured : w.estimated).append(")\n");
                for (Map.Entry<String, String> e : pr.sources.entrySet()) {
                    sb.append("• ").append(e.getKey()).append(": ").append(e.getValue()).append("\n");
                }
                sb.append("\n");
            }
        }
        appendFile(sb, w.aboutLicensesTitle, new File(profilesDir.getParentFile(), "LICENSES.md"));
        appendFile(sb, w.aboutChangelogTitle, new File(profilesDir, "CHANGELOG.txt"));
        appendFile(sb, w.aboutSpektrafilmTitle, new File(profilesDir, "SPEKTRAFILM_LICENSE.txt"));

        JTextArea area = new JTextArea(sb.toString(), 22, 64);
        area.setEditable(false);
        area.setLineWrap(true);
        area.setWrapStyleWord(true);
        JOptionPane.showMessageDialog(this, new JScrollPane(area), w.aboutTitle, JOptionPane.PLAIN_MESSAGE);
    }

    private static void appendFile(StringBuilder sb, String heading, File f) {
        if (f == null || !f.isFile()) {
            return;
        }
        try {
            byte[] bytes = Files.readAllBytes(f.toPath());
            sb.append("=== ").append(heading).append(" ===\n")
                    .append(new String(bytes, StandardCharsets.UTF_8).trim()).append("\n\n");
        } catch (IOException ignored) {
        }
    }

    private static File resolveProfilesDir(String[] args) {
        if (args != null && args.length > 0 && new File(args[0], "film").isDirectory()) {
            return new File(args[0]);
        }
        File local = new File("profiles");
        if (new File(local, "film").isDirectory()) {
            return local;
        }
        File parent = new File("../profiles");
        if (new File(parent, "film").isDirectory()) {
            return parent;
        }
        return local;
    }

    private static Color argb(int c) {
        return new Color((c >>> 16) & 0xFF, (c >>> 8) & 0xFF, c & 0xFF, (c >>> 24) & 0xFF);
    }

    private static void deleteRecursively(File f) {
        if (f == null || !f.exists()) {
            return;
        }
        if (f.isDirectory()) {
            File[] children = f.listFiles();
            if (children != null) {
                for (int i = 0; i < children.length; i++) {
                    deleteRecursively(children[i]);
                }
            }
        }
        //noinspection ResultOfMethodCallIgnored
        f.delete();
    }

    private static final class PreviewCanvas extends JPanel {
        private BufferedImage image;
        private ThemePalette palette = ThemePalette.SILVER;

        void setPalette(ThemePalette p) {
            this.palette = p;
            repaint();
        }

        void setImage(BufferedImage img) {
            this.image = img;
            repaint();
        }

        @Override
        protected void paintComponent(Graphics g) {
            super.paintComponent(g);
            Graphics2D g2 = (Graphics2D) g.create();
            try {
                g2.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON);
                g2.setRenderingHint(RenderingHints.KEY_INTERPOLATION, RenderingHints.VALUE_INTERPOLATION_BILINEAR);
                int w = getWidth();
                int h = getHeight();
                g2.setColor(argb(palette.pit));
                g2.fillRoundRect(0, 0, w - 1, h - 1, 16, 16);

                if (image != null) {
                    int pad = 12;
                    double scale = Math.min((w - 2.0 * pad) / image.getWidth(), (h - 2.0 * pad) / image.getHeight());
                    int dw = Math.max(1, (int) Math.round(image.getWidth() * scale));
                    int dh = Math.max(1, (int) Math.round(image.getHeight() * scale));
                    int x = (w - dw) / 2;
                    int y = (h - dh) / 2;
                    g2.drawImage(image, x, y, dw, dh, null);
                }
                g2.setColor(argb(palette.line));
                g2.drawRoundRect(0, 0, w - 1, h - 1, 16, 16);
            } finally {
                g2.dispose();
            }
        }
    }
}
