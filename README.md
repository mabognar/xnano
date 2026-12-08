# xnano
terminal text editor - fast, easy-to-use, modern features  

<img width="852" height="700" alt="xnano1" src="https://github.com/user-attachments/assets/479e8c56-5a40-4312-abf8-1fed286b20b7" />
<img width="852" height="700" alt="xnano2" src="https://github.com/user-attachments/assets/1c4ea614-51ed-467b-b7bf-d16f84ae9b25" />
<img width="852" height="700" alt="xnano3" src="https://github.com/user-attachments/assets/e994620c-7c5a-49dc-b460-2459c0133f48" />


## Install with Homebrew (macOS, Linux, and WSL 2)

If you already have Homebrew installed, run:

```bash
brew install mabognar/tap/xnano
```

To upgrade later:

```bash
brew update && brew upgrade xnano
```

> **Note:** macOS builds require Apple Silicon (arm64). On Windows, Homebrew requires **WSL 2** (x86_64 or arm64).

### Installing Homebrew (if needed)

0. **Windows Subsystem for Linux (WSL 2) -**
   If needed, install WSL 2 on your Windows 11 machine:
   ```bash
   wsl --install
   ``` 
   Reboot, then install a distribution.
   ```bash
   wsl --list --online
   wsl install ubuntu  #for example
   ```

1. **Linux and WSL 2 prerequisites** *(macOS users skip to Step 2)* — install the required build and utility tools for your distribution:

   ```bash
   # Debian / Ubuntu / WSL 2
   sudo apt-get update && sudo apt-get install build-essential procps curl file git
   ```
   ```bash
   # Fedora
   sudo dnf group install development-tools && sudo dnf install procps-ng curl file
   ```
   ```bash
   # Arch Linux
   sudo pacman -S base-devel procps-ng curl file git
   ```

2. **Run the official Homebrew installer** (macOS, Linux, and WSL 2):

   ```bash
   /bin/bash -c "$(curl -fsSL [https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh](https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh))"
   ```

3. **Add Homebrew to your `PATH`:**

   On **macOS (Apple Silicon / zsh)**:
   ```bash
   echo 'eval "$(/opt/homebrew/bin/brew shellenv)"' >> ~/.zprofile
   eval "$(/opt/homebrew/bin/brew shellenv)"
   ```

   On **Linux and WSL 2 (Bash)**:
   ```bash
   echo 'eval "$(/home/linuxbrew/.linuxbrew/bin/brew shellenv)"' >> ~/.bashrc
   eval "$(/home/linuxbrew/.linuxbrew/bin/brew shellenv)"
   ```
   *(If you use `zsh` on Linux or WSL 2, replace `~/.bashrc` with `~/.zshrc`.)*


4. **Verify Homebrew and install `xnano`:**

   ```bash
   brew --version
   brew install mabognar/tap/xnano
   xnano
   ```


## Download Binaries
For macOS and Linux (.deb) binaries, go to
````
https://github.com/mabognar/xnano/releases/latest
````


## Build from source
If you have Rust/Cargo installed,
```bash
cargo install xnano
```


## Important Notes
### MacOS Users
    - On MacOS, make sure you have 'Use Option as Meta' selected in your terminal settings
### Configuration
    - Mouse is supported for some actions
    - Settings are stored in ~/.config/xnano/xnanorc
    - Themes are stored in ~/.config/xnano/themes
    - Additional .tmTheme themes can be added to ~/.config/xnano/themes
