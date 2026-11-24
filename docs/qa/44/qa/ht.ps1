$ErrorActionPreference='Stop'
. 'C:\Users\angel\dev\qa44\bench\focus.ps1'
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class H44 {
 [StructLayout(LayoutKind.Sequential)] public struct R { public int l,t,r,b; }
 [StructLayout(LayoutKind.Sequential)] public struct P { public int x,y; }
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
 [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out R r);
 [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref P p);
 [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
 [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
 public static IntPtr L(int x,int y){ return (IntPtr)((y<<16)|(x&0xffff)); }
}
'@
[void][H44]::SetProcessDPIAware()
$Root='C:\Users\angel\dev\qa44ht'
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
Set-Content "$Root\state\config.toml" "cmd = `"bash`"`nsocket = `"qa44ht`"" -Encoding ASCII
$env:LOCALAPPDATA="$Root\local"; $env:AGM_STATE_DIR="$Root\state"
$p = Start-Process 'C:\Users\angel\dev\qa44bin\hooks\agcia.exe' -ArgumentList '--cmd','bash','--no-tmux','--socket','qa44ht' -PassThru
Start-Sleep 7
try {
$h = Get-AppWindow $p
$r = New-Object H44+R; [void][H44]::GetWindowRect($h,[ref]$r)
$c = New-Object H44+R; [void][H44]::GetClientRect($h,[ref]$c)
$o = New-Object H44+P; [void][H44]::ClientToScreen($h,[ref]$o)
"win $($r.l),$($r.t) $($r.r),$($r.b); cliente origen $($o.x),$($o.y) $($c.r)x$($c.b)"
function Hit($x,$y){ [void][H44]::SendMessage($h,0x200,[IntPtr]0,[H44]::L(($x-$o.x),($y-$o.y))); [void][H44]::SendMessage($h,0x200,[IntPtr]0,[H44]::L(($x-$o.x),($y-$o.y))); [int][H44]::SendMessage($h,0x84,[IntPtr]0,[H44]::L($x,$y)) }
$W=$c.r
# x,y relativos al origen del cliente
$pts = [ordered]@{ logo=@(30,16); archivo_izq=@(62,16); archivo_centro=@(90,16); archivo_der=@(112,16); archivo_y9=@(90,9); archivo_y6=@(90,6); archivo_y3=@(90,3); tras_archivo=@(130,16); drag_medio=@(600,16); drag_y9=@(600,9); min=@(($W-115),16); max=@(($W-69),16); close=@(($W-23),16);  cliente=@(600,200) }
foreach($k in $pts.Keys){ "{0,-16} ({1},{2}) -> {3}" -f $k,$pts[$k][0],$pts[$k][1],(Hit ($o.x+$pts[$k][0]) ($o.y+$pts[$k][1])) }
$L=$r.l;$T=$r.t;$R=$r.r;$B=$r.b;$mx=[int](($L+$R)/2);$my=[int](($T+$B)/2)
$e=[ordered]@{ izq2=@(($L+2),$my); der3=@(($R-3),$my); inf2=@($mx,($B-2)); sup2=@($mx,($T+2)); sup_archivo_y2=@(($o.x+90),($T+2)); esq_si=@(($L+2),($T+2)) }
foreach($k in $e.Keys){ "{0,-16} -> {1}" -f $k,[int][H44]::SendMessage($h,0x84,[IntPtr]0,[H44]::L($e[$k][0],$e[$k][1])) }
} finally { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
