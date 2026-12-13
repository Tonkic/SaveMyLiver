using System;
using System.Drawing;
using System.Windows.Forms;

// Launch manually inside the test session. No hooks, automation or network.
class WindowPair : Form {
    int clicks, frame;
    readonly Timer timer = new Timer { Interval = 15 };
    WindowPair(int index) {
        Text = "WindowPair " + index;
        AutoScaleMode = AutoScaleMode.None;
        ClientSize = new Size(480 + index * 80, 300);
        StartPosition = FormStartPosition.Manual;
        Location = new Point(40 + 520 * index, 60);
        DoubleBuffered = true;
        var button = new Button { Bounds = new Rectangle(40,40,240,70), Text = "Clicks: 0" };
        button.Click += delegate { button.Text = "Clicks: " + (++clicks); };
        Controls.Add(button);
        timer.Tick += delegate { ++frame; Invalidate(); };
        FormClosed += delegate { timer.Dispose(); if (Application.OpenForms.Count == 0) Application.ExitThread(); };
        timer.Start();
    }
    protected override void OnPaint(PaintEventArgs e) {
        e.Graphics.Clear(Color.FromArgb(25, 60, frame & 255));
        e.Graphics.DrawString(Text + " / " + frame, Font, Brushes.White, 40, 200);
    }
    [STAThread] static void Main() {
        Application.EnableVisualStyles();
        new WindowPair(0).Show(); new WindowPair(1).Show(); Application.Run();
    }
}
