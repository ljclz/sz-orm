' sz-orm L2 runner 无窗启动器（黑框教训：Task Scheduler 直拉 cmd/exe 闪黑框）
' 用法：wscript.exe D:\www\test\鲜视达\rust\sz-orm\scripts\ci\run_hidden.vbs "<cmd>"
' 模板=szrsql-patrol/lianguanjia 同款 run_hidden.vbs
Dim arg, shell
arg = ""
If WScript.Arguments.Count > 0 Then arg = WScript.Arguments(0)
Set shell = CreateObject("WScript.Shell")
shell.Run Chr(34) & arg & Chr(34), 0, False
