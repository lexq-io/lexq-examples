<?php

return [
    'disks' => [
        // Laravel's own settings for this disk add routes under /storage that read and write files
        // for a caller with a signed URL. This service stores no files, so it leaves these routes
        // out. A service that keeps them needs an APP_KEY, which signs those URLs.
        'local' => [
            'driver' => 'local',
            'root' => storage_path('app/private'),
        ],
    ],
];
