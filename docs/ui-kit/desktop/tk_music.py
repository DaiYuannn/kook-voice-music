from tkinter import ttk

def setup(root):
    style = ttk.Style(root)
    style.configure('KM.TFrame', background='#10151e')
    style.configure('KM.TLabel', background='#10151e', foreground='#a7b5c8')
    style.configure('Title.KM.TLabel', foreground='#f3f7fc',
                    font=('Microsoft YaHei UI', 17, 'bold'))
    style.configure('KM.TButton', padding=(12, 8))
    style.configure('KM.Horizontal.TProgressbar', background='#68e4c0',
                    troughcolor='#344255')

if __name__ == '__main__':
    import tkinter as tk
    app = tk.Tk()
    app.title('KOOK Music')
    setup(app)
    panel = ttk.Frame(app, style='KM.TFrame', padding=24)
    panel.pack(fill='both', expand=True)
    ttk.Label(panel, text='KOOK MUSIC   /   离线预览', style='KM.TLabel').pack(anchor='w')
    ttk.Label(panel, text='沿海夜车', style='Title.KM.TLabel').pack(anchor='w', pady=8)
    ttk.Progressbar(panel, style='KM.Horizontal.TProgressbar',
                    length=340, value=35).pack(fill='x')
    ttk.Label(panel, text='1:18  /  3:42', style='KM.TLabel').pack(anchor='w')
    app.mainloop()
