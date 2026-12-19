// Private working sets for one isolated x64 GitFlux test process and descendants.
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class FluxMetrics {
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeoutW(IntPtr h, uint msg, IntPtr w, IntPtr l, uint flags, uint ms, out UIntPtr result);
    public static bool Responds(IntPtr h) => SendMessageTimeoutW(h,0,IntPtr.Zero,IntPtr.Zero,2,150,out _) != IntPtr.Zero;
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x,int y,int w,int height,uint flags);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h,int command);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h,uint attr,out uint value,int size);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd,out Rect r);
    public static void ShowProbe(IntPtr h) {
        ShowWindow(h,9);
        if(!GetWindowRect(h,out var bounds)) throw new Exception("Missing probe bounds");
        int x=Math.Max(0,GetSystemMetrics(0)-(bounds.w-bounds.x)-32);
        if(!SetWindowPos(h,new IntPtr(-1),x,24,0,0,0x51)) throw new Exception("Could not show probe");
    }
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(long point);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd,out Rect r);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr hwnd,ref long pt);
    [DllImport("dwmapi.dll")] static extern int DwmGetCompositionTimingInfo(IntPtr hwnd, ref Timing t);
    [StructLayout(LayoutKind.Sequential)]
    struct Rect { public int x,y,w,h; }
    [StructLayout(LayoutKind.Sequential, Pack=1)]
    struct Timing {
        public uint size, hzNum, hzDen;
        public ulong period, composition, vblank, refresh;
        public uint dxRefresh;
        public ulong compose,frame;
        public uint dxPresent;
        public ulong refreshFrame,submit;
        public uint dxSubmit;
        public ulong confirmed;
        public uint dxConfirmed;
        public ulong refreshConfirmed;
        public uint dxRefreshConfirmed;
        public ulong late;
        public uint outstanding;
        public ulong frameDisplayed,displayTime,displayRefresh,frameComplete,completeTime,
            framePending,pendingTime,displayed,complete,pending,available,dropped,missed,nextDisplayed,
            nextPresented,refreshDisplayed,refreshPresented,started,received,drawn,empty;
    }
    public static string Visibility(IntPtr h) {
        long origin=0;
        if(!ClientToScreen(h,ref origin) || !GetClientRect(h,out var rect)) throw new Exception("Missing test window");
        int visible=0;
        for (int i=1;i<=5;i+=2)
            for (int j=1;j<=5;j+=2)
                if (WindowFromPoint(origin + rect.w*i/6 + ((long)(rect.h*j/6)<<32))==h) visible++;
        var t=new Timing{size=(uint)Marshal.SizeOf<Timing>()};
        int hr=DwmGetCompositionTimingInfo(IntPtr.Zero,ref t);
        if(hr<0) Marshal.ThrowExceptionForHR(hr);
        hr=DwmGetWindowAttribute(h,14,out uint cloaked,4);
        if(hr<0) Marshal.ThrowExceptionForHR(hr);
        if(IsIconic(h)||!IsWindowVisible(h)||cloaked!=0||rect.w==0||rect.h==0) visible=0;
        return string.Join(",",DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(),GetForegroundWindow()==h?1:0,visible,rect.w,rect.h,t.hzNum,t.hzDen,IsWindowVisible(h)?1:0,IsIconic(h)?1:0,cloaked,(int)origin,(int)(origin>>32));
    }
    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
    struct Entry {
        public uint size,usage,pid;
        public UIntPtr heap;
        public uint module,threads,parent;
        public int priority;
        public uint flags;
        [MarshalAs(UnmanagedType.ByValTStr,SizeConst=260)] public string file;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Counters {
        public uint size,faults;
        public ulong peakWS,ws,peakPaged,paged,peakNonPaged,nonPaged,pageFile,peakFile,priv,privateWS,shared;
    }
    [DllImport("kernel32.dll")] static extern IntPtr CreateToolhelp32Snapshot(uint flags,uint pid);
    [DllImport("kernel32.dll")] static extern bool Process32FirstW(IntPtr h,ref Entry e);
    [DllImport("kernel32.dll")] static extern bool Process32NextW(IntPtr h,ref Entry e);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint access,bool inherit,uint pid);
    [DllImport("kernel32.dll")] static extern bool K32GetProcessMemoryInfo(IntPtr h,ref Counters c,uint size);

    public static ulong[] Tree(int root) {
        var snap=CreateToolhelp32Snapshot(2,0);
        if(snap==new IntPtr(-1)) throw new Exception("PROCESS snapshot failed");
        var all=new List<(uint pid,uint parent)>();
        try {
            var entry=new Entry {size=(uint)Marshal.SizeOf<Entry>()};
            if(!Process32FirstW(snap,ref entry)) throw new Exception("PROCESS enumeration failed");
            do { all.Add((entry.pid,entry.parent)); } while(Process32NextW(snap,ref entry));
        } finally { CloseHandle(snap); }
        var ids=new HashSet<uint>{(uint)root};
        int n;
        do {
            n=ids.Count;
            foreach(var p in all) if(ids.Contains(p.parent)) ids.Add(p.pid);
        } while(ids.Count!=n);
        ulong[] total=new ulong[3];
        foreach(var id in ids) {
            IntPtr h=OpenProcess(0x410,false,id);
            if(h==IntPtr.Zero && id!=root) continue; // short-lived child already exited
            try {
                var c=new Counters {size=(uint)Marshal.SizeOf<Counters>()};
                if(K32GetProcessMemoryInfo(h,ref c,c.size)){
                    if(id==root && c.ws>0 && c.privateWS==0) throw new Exception("Private WS unavailable");
                    total[0]++;total[1]+=c.privateWS;total[2]+=c.ws;
                } else if(id==root) throw new Exception("Missing root counters");
            } finally { if(h!=IntPtr.Zero) CloseHandle(h); }
        }
        return total;
    }
}
