#include <SFML/Graphics.hpp>
#include <SFML/Window/WindowHandle.hpp>

#include <windows.h>
#include <iostream>
#include <cwchar>

HWND FindWorkerW()
{
    HWND worker = nullptr;

    HWND progman = FindWindowW(L"Progman", nullptr);

    if (!progman)
        return nullptr;


    DWORD_PTR result = 0;

    SendMessageTimeoutW(
        progman,
        0x052C,
        0,
        0,
        SMTO_NORMAL,
        1000,
        &result
    );


    EnumWindows(
        [](HWND hwnd, LPARAM lParam)->BOOL
        {
            wchar_t className[256];

            GetClassNameW(
                hwnd,
                className,
                256
            );


            if (wcscmp(className, L"WorkerW") == 0)
            {
                HWND shellView = FindWindowExW(
                    hwnd,
                    nullptr,
                    L"SHELLDLL_DefView",
                    nullptr
                );


                // WorkerW без значков
                if (!shellView)
                {
                    *(HWND*)lParam = hwnd;
                    return FALSE;
                }
            }

            return TRUE;

        },
        (LPARAM)&worker
    );


    return worker;
}

int main()
{

    sf::RenderWindow window(
        sf::VideoMode({1920,1080}),
        "Wallpaper",
        sf::Style::None
    );


    window.setFramerateLimit(60);


    HWND hwnd =
        (HWND)window.getNativeHandle();


    HWND worker =
        FindWorkerW();
    std::wcout << L"WorkerW handle: " << worker << L"\n";

EnumWindows(
[](HWND hwnd, LPARAM)
{
    wchar_t name[256];
    GetClassNameW(hwnd,name,256);

    std::wcout << name << L"\n";

    return TRUE;
},
0);
if(worker)
{
    LONG_PTR style = GetWindowLongPtr(hwnd, GWL_STYLE);

    style &= ~WS_CAPTION;
    style &= ~WS_THICKFRAME;
    style |= WS_VISIBLE;

    SetWindowLongPtr(
        hwnd,
        GWL_STYLE,
        style
    );


    SetWindowPos(
    hwnd,
    worker,
    0,
    0,
    GetSystemMetrics(SM_CXSCREEN),
    GetSystemMetrics(SM_CYSCREEN),
    SWP_NOACTIVATE | SWP_SHOWWINDOW
);
}
    else
    {
        std::cout<<"WorkerW not found\n";


        SetWindowPos(
            hwnd,
            HWND_BOTTOM,
            0,
            0,
            1920,
            1080,
            SWP_SHOWWINDOW
        );
    }



    sf::CircleShape circle(100);
    circle.setFillColor(sf::Color::Green);
    circle.setPosition({500,400});



    while(window.isOpen())
    {

        while(auto event = window.pollEvent())
        {
            if(event->is<sf::Event::Closed>())
                window.close();
        }


        window.clear(
            sf::Color(40,120,200)
        );


        window.draw(circle);


        window.display();
    }


}